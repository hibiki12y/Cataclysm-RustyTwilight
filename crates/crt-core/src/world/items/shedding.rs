//! BN `make_drop_preview` and `reorder_for_dropping`: several drops at once.
//! A plan changes nothing. The caller performs its entries as ordinary drops.
use std::{
    cmp::Reverse,
    collections::{BTreeMap, VecDeque},
};

use serde::{Deserialize, Serialize};

use crate::{ItemInstance, Load, Outcome, Point, World};

/// What leaves the pack together with a worn bag, each with its amount.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct BagDrop {
    /// It fits into the bag and stays with it on the ground.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub contents: Vec<(u64, u16)>,
    /// The remaining pockets do not hold it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub spilled: Vec<(u64, u16)>,
}

/// One entry of a plan, in the order in which the items leave the survivor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlannedDrop {
    pub id: u64,
    /// Units selected in the list, including the charges inside a pack.
    pub count: u16,
    /// Nobody chose this item. It no longer fits in the remaining pockets.
    pub automatic: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DropPlan {
    pub drops: Vec<PlannedDrop>,
    /// The worn bags among them that [`World::drop_bag`] puts down. Their
    /// things are entries of `drops` too, right before the bag.
    pub bags: BTreeMap<u64, BagDrop>,
    /// What the survivor carries after the last drop.
    pub load: Load,
}

impl World<'_> {
    /// Count loose charges only when they can move separately. A pack with
    /// shared state such as a conjuration timer still moves as one item.
    pub fn drop_units(&self, it: ItemInstance) -> u16 {
        self.pack_charges_for(it)
            .filter(|&n| n > it.count && self.divisible(it.id))
            .unwrap_or(it.count)
    }

    /// Validate the target before dividing anything. Charge only for the part
    /// that leaves the bag, and keep an equipped remainder in its slot.
    pub(in crate::world) fn drop_charge_cost(
        &self,
        id: u64,
        count: u16,
        position: Point,
    ) -> Result<u32, Outcome> {
        let it = self.instance(id).ok_or(Outcome::Blocked)?;
        let cost = self.drop_cost(id, it.count)?;
        if it.count != 1
            || count == 0
            || count >= self.drop_units(it)
            || !self.can_drop_at(position)
        {
            return Err(Outcome::Blocked);
        }
        if it.equipped {
            return Ok(cost);
        }
        let (weight, volume) = self.transfer_dimensions(id, u32::from(count));
        Ok(self.handling_cost_for_size(it, weight, volume))
    }

    /// Whether a list of drops can hold the item. A worn bag counts even if
    /// its contents do not fit elsewhere, because the plan drops those too.
    pub fn can_plan_drop(&self, id: u64) -> bool {
        self.instance(id).is_some_and(|it| {
            matches!(
                self.drop_cost(id, it.count),
                Ok(_) | Err(Outcome::NoStorage)
            )
        })
    }

    /// The weapon goes first, then the bag from the smallest item up, and
    /// the clothing with the most storage before the rest. BN chooses what
    /// falls out of a dropped bag at random. A preview must not use up a
    /// random number, so the largest item that nobody marked as a favourite
    /// falls out first.
    pub fn plan_drops(&self, chosen: &BTreeMap<u64, u16>) -> DropPlan {
        let mut weapon = self.weapon_instance();
        let mut worn = self.items.worn.clone();
        let mut held = Vec::new();
        let mut packed = Vec::new();
        let mut clothes = Vec::new();
        for (&id, &count) in chosen {
            let Some(it) = self.instance(id).filter(|it| it.position.is_none()) else {
                continue;
            };
            let units = self.drop_units(it);
            let count = count.min(units);
            if count == 0 {
                continue;
            }
            let whole = self.dimensions(it);
            // The rest of a split stack rounds its size on its own.
            let rest = self.transfer_dimensions(id, u32::from(units - count));
            let entry = (
                if it.equipped && count < units {
                    0
                } else {
                    whole.1.saturating_sub(rest.1)
                },
                whole.0.saturating_sub(rest.0),
                PlannedDrop {
                    id,
                    count,
                    automatic: false,
                },
            );
            if weapon == Some(id) {
                if count == units {
                    weapon = None;
                }
                held.push(entry);
            } else if worn.ids().any(|other| other == id) {
                worn = worn.without(id);
                clothes.push(entry);
            } else {
                packed.push(entry);
            }
        }
        // Without its slot, a dropped weapon or garment counts as packed. Its
        // whole size then leaves the load like that of any other item.
        let mut load = self.load_with(weapon, &worn, None);
        for (volume, weight, _) in held.iter().chain(&packed).chain(&clothes) {
            load.volume_ml = load.volume_ml.saturating_sub(*volume);
            load.weight_mg = load.weight_mg.saturating_sub(*weight);
        }
        if !chosen.is_empty() && self.limited_inventory() && load.volume_ml > load.storage_ml {
            let mut loose: Vec<_> = self
                .instances()
                .filter(|it| it.position.is_none() && !it.equipped)
                .filter(|it| {
                    !chosen.contains_key(&it.id) && self.drop_cost(it.id, it.count).is_ok()
                })
                .map(|it| {
                    let (weight, volume) = self.dimensions(it);
                    (self.item_favorite(it.id), volume, weight, it)
                })
                .filter(|&(_, volume, ..)| volume > 0)
                .collect();
            loose.sort_by_key(|&(favorite, volume, _, it)| (favorite, Reverse(volume), it.id));
            for (_, volume, weight, it) in loose {
                if load.volume_ml <= load.storage_ml {
                    break;
                }
                load.volume_ml = load.volume_ml.saturating_sub(volume);
                load.weight_mg = load.weight_mg.saturating_sub(weight);
                packed.push((
                    volume,
                    weight,
                    PlannedDrop {
                        id: it.id,
                        count: self.drop_units(it),
                        automatic: true,
                    },
                ));
            }
        }
        packed.sort_by_key(|&(volume, _, drop)| (volume, drop.id));
        clothes.sort_by_key(|&(_, _, drop)| (Reverse(self.bag_storage(drop.id)), drop.id));
        let mut plan = DropPlan {
            drops: held.into_iter().map(|(_, _, drop)| drop).collect(),
            bags: BTreeMap::new(),
            load,
        };
        let packed = packed.into_iter().map(|(_, _, drop)| drop).collect();
        let clothes = clothes.into_iter().map(|(_, _, drop)| drop).collect();
        if self.keeps_bags_together() {
            self.fill_bags(&mut plan, packed, clothes);
        } else {
            plan.drops.extend(packed);
            plan.drops.extend(clothes);
        }
        plan
    }

    /// BN `reorder_for_dropping`: each bag takes the smallest things that are
    /// left, as long as they fit. Unlike there, what fits into no bag leaves
    /// the pack before the bags, so that the pockets hold the rest.
    fn fill_bags(&self, plan: &mut DropPlan, packed: Vec<PlannedDrop>, clothes: Vec<PlannedDrop>) {
        let size = |drop: &PlannedDrop| self.drop_volume(drop.id, drop.count);
        let mut left = VecDeque::from(packed);
        let mut filled = Vec::new();
        for bag in clothes {
            let mut room = self.bag_storage(bag.id);
            let mut contents = Vec::new();
            while let Some(next) = left.front().copied().filter(|it| size(it) <= room) {
                room -= size(&next);
                contents.push(next);
                left.pop_front();
            }
            filled.push((bag, contents));
        }
        let (fallen, loose): (Vec<_>, Vec<_>) = left.into_iter().partition(|it| it.automatic);
        // In the order in which the plan chose them.
        let mut fallen = fallen;
        fallen.sort_by_key(|it| (self.item_favorite(it.id), Reverse(size(it)), it.id));
        let mut fallen = VecDeque::from(fallen);
        let mut carried: u64 = filled
            .iter()
            .flat_map(|(_, contents)| contents)
            .chain(&fallen)
            .map(size)
            .fold(plan.load.volume_ml, u64::saturating_add);
        let mut storage = filled
            .iter()
            .map(|(bag, _)| self.bag_storage(bag.id))
            .fold(plan.load.storage_ml, u64::saturating_add);
        plan.drops.extend(loose);
        for at in 0..filled.len() {
            let (bag, contents) = (filled[at].0, std::mem::take(&mut filled[at].1));
            storage = storage.saturating_sub(self.bag_storage(bag.id));
            carried = contents.iter().map(size).fold(carried, u64::saturating_sub);
            let mut spilled = Vec::new();
            while carried > storage {
                // The things of a later bag tumble down when nothing else is left.
                let next = match fallen.pop_front() {
                    Some(next) => Some(next),
                    None => {
                        let mut later = filled[at + 1..].iter_mut().rev();
                        later.find_map(|(_, contents)| contents.pop())
                    }
                };
                let Some(next) = next else { break };
                carried = carried.saturating_sub(size(&next));
                spilled.push(next);
            }
            let parts = |drops: &[PlannedDrop]| -> Vec<_> {
                drops.iter().map(|it| (it.id, it.count)).collect()
            };
            if !(contents.is_empty() && spilled.is_empty()) {
                let load = BagDrop {
                    contents: parts(&contents),
                    spilled: parts(&spilled),
                };
                plan.bags.insert(bag.id, load);
            }
            plan.drops.extend(contents);
            plan.drops.extend(spilled);
            plan.drops.push(bag);
        }
        // Without a bag among the drops they cost what other drops cost.
        plan.drops.extend(fallen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Catalog, MapSpec, Point, Survivor, Wave};
    use serde_json::json;
    use std::{path::Path, sync::OnceLock};

    fn yard(items: &[&str]) -> (World<'static>, Vec<u64>) {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        let data = DATA.get_or_init(|| {
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
        });
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": ["....."], "fill_ter": "t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.set_manual_pickup(true);
        w.enable_injuries().unwrap();
        w.enable_senses(crate::Calendar::default()).unwrap();
        w.enable_combat().unwrap();
        let ids = items
            .iter()
            .map(|id| w.give_starting_item(data.item_kind(id).unwrap()).unwrap())
            .collect();
        (w, ids)
    }

    /// What: the load of a plan is the load after its drops, and each entry
    /// is legal in its turn.
    /// Why: the header shows this load before the player confirms, and BN
    /// lets a full bag go together with whatever fits nowhere else.
    /// How: wear a backpack over rocks and a favourite, choose the backpack
    /// alone, compare the preview with the world after the real drops.
    #[test]
    fn a_dropped_bag_takes_along_what_no_longer_fits() {
        let (mut w, ids) = yard(&["backpack", "rock", "rock", "2x4", "rag"]);
        let [bag, first, second, plank, rag] = ids[..] else {
            unreachable!()
        };
        let worn = w.apply(Action::ToggleInstance(bag));
        assert!(matches!(worn, Outcome::Worn(_)), "{worn:?}");
        w.set_item_favorite(plank, true).unwrap();
        assert_eq!(w.drop_cost(bag, 1), Err(Outcome::NoStorage));
        assert!(w.can_plan_drop(bag));

        let plan = w.plan_drops(&BTreeMap::from([(bag, 1), (first, 1)]));
        let order: Vec<_> = plan.drops.iter().map(|d| (d.id, d.automatic)).collect();
        assert_eq!(order.last(), Some(&(bag, false)), "{order:?}");
        assert!(order.contains(&(first, false)) && order.contains(&(plank, true)));
        assert!(order.contains(&(second, true)) && order.contains(&(rag, true)));
        assert!(plan.load.volume_ml <= plan.load.storage_ml);
        for drop in &plan.drops {
            let outcome = w.apply(Action::Drop {
                id: drop.id,
                count: drop.count,
                position: Point { x: 0, y: 0 },
            });
            assert!(
                matches!(outcome, Outcome::Dropped(_)),
                "{drop:?} {outcome:?}"
            );
        }
        assert_eq!(w.load(), plan.load);
    }

    /// What: a part of a stack and a held weapon leave the right load.
    /// Why: a held item takes no pocket space, and a split stack keeps the
    /// weight of what stays behind.
    /// How: hold a bat, choose it alone, then choose nothing.
    #[test]
    fn a_held_item_frees_no_pocket_space() {
        let (mut w, ids) = yard(&["backpack", "bat", "rock"]);
        w.apply(Action::ToggleInstance(ids[0]));
        let held = w.apply(Action::ToggleInstance(ids[1]));
        assert!(matches!(held, Outcome::Wielded(_)), "{held:?}");
        let before = w.load();
        let plan = w.plan_drops(&BTreeMap::from([(ids[1], 1)]));
        assert_eq!(plan.drops.len(), 1);
        assert_eq!(plan.load.volume_ml, before.volume_ml);
        assert!(plan.load.weight_mg < before.weight_mg);
        assert_eq!(w.plan_drops(&BTreeMap::new()).load, before);
    }

    /// Invalid amounts and unreachable squares must never split the pack.
    /// Try both without spending moves, then pay for just three of ten stones.
    #[test]
    fn a_refused_drop_keeps_a_single_pack() {
        let (mut w, ids) = yard(&["pebble"]);
        let id = ids[0];
        let here = w.player();
        let drop = |count, position| Action::DropCharges {
            id,
            count,
            position,
        };
        for action in [drop(0, here), drop(10, here), drop(3, Point { x: 4, y: 0 })] {
            assert_eq!(w.apply(action), Outcome::Blocked);
            assert_eq!(w.instances().count(), 1);
            assert_eq!(w.loose_rounds(id), Some(10));
            assert_eq!(w.elapsed_moves(), 0);
        }
        let expected = w.plan_drops(&BTreeMap::from([(id, 3)])).load;
        let (weight, volume) = w.transfer_dimensions(id, 3);
        let cost = w.handling_cost_for_size(w.instance(id).unwrap(), weight, volume);
        assert!(cost < w.drop_cost(id, 1).unwrap());
        assert!(matches!(w.apply(drop(3, here)), Outcome::Dropped(_)));
        assert_eq!(w.load(), expected);
        assert_eq!(w.elapsed_moves(), u64::from(cost));
        assert_eq!(w.loose_rounds(id), Some(7));
        let part = w.ground_instances_at(here).next().unwrap();
        assert_eq!(w.loose_rounds(part.id), Some(3));
    }
}
