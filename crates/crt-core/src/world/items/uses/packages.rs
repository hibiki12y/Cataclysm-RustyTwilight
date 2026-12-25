//! Unpacking BN packages (`unpack_actor::use`) and assembling disintegrating
//! ammo belts (`ammobelt_actor::use`).
use std::cmp::Reverse;

use super::{UseDenial, UseReport, Used};
use crate::{
    catalog::{AmmoBelt, Unpack},
    crafting::Alterations,
    random::Random,
    world::{
        gates,
        items::{ammunition::Load, found::separate_with, Item},
        World,
    },
};

const UNPACK_SEED: u64 = 0x756e_7061_636b_0001;

impl<'a> World<'a> {
    /// BN `unpack_actor::use`: consume the package, draw its item group,
    /// propagate `items_fit` (or consecutive armor fit flags), and drop the
    /// contents at the survivor's square.
    pub(super) fn unpack(&self, id: u64, rule: &Unpack) -> Option<Result<Used<'a>, UseDenial>> {
        let data = self.map.catalog();
        if !data.has_cargo_group(&rule.group) {
            return None;
        }
        let kind = self.instance(id)?.kind;
        if !self.can_drop_at(self.player) {
            return Some(Err(UseDenial::NoRoom));
        }
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let mut rng = Random(seed ^ UNPACK_SEED ^ id.rotate_left(17) ^ self.elapsed_moves);
        let pieces = data.cargo_group(&rule.group, &mut rng).ok()?;

        let mut next = self.clone();
        let seal_solids = self.in_wave(gates::B_SEALED_CANS);
        let mut puts = Vec::new();
        for piece in &pieces {
            separate_with(data, piece, None, seal_solids, &mut puts);
        }
        let mut stack = Vec::new();
        let mut last_armor: Option<(Item, bool)> = None;
        for mut put in puts {
            if put.loose {
                continue;
            }
            if let Some(item_kind) = data.item_kind(&put.gear.id) {
                if next.armor_stats(item_kind).is_some() {
                    let fitted = if rule.items_fit {
                        true
                    } else if let Some((prev, was_fit)) = last_armor {
                        prev == item_kind && was_fit
                    } else {
                        false
                    };
                    if fitted && next.garment_sizing_enabled() {
                        let alt = Alterations {
                            fitted: true,
                            ..Default::default()
                        };
                        if next.valid_alterations(item_kind, 0, alt) {
                            put.gear.alterations = Some(alt);
                        }
                    }
                    last_armor = Some((item_kind, fitted));
                }
            }
            stack.push(put.gear);
        }
        if !stack.is_empty() && next.place_bn_stack(next.player, &stack).is_err() {
            return Some(Err(UseDenial::NoRoom));
        }
        if next.items.weapon == Some(id) {
            next.items.equip_weapon(None);
        }
        next.items.worn.remove(id);
        next.items.consume_one(id);
        Some(Ok(Used {
            world: next,
            report: UseReport {
                before: kind,
                after: kind,
                moves: 0,
                care: None,
            },
        }))
    }

    /// BN `ammobelt_actor::use`: combine carried belt linkages (starting with
    /// `id`) and matching carried loose ammunition into a loaded belt magazine.
    /// Refuses cleanly without changing state if either is missing.
    pub(super) fn assemble_ammobelt(
        &self,
        id: u64,
        rule: &AmmoBelt,
    ) -> Option<Result<Used<'a>, UseDenial>> {
        if !self.ranged_enabled() {
            return None;
        }
        let data = self.map.catalog();
        let from = self.instance(id)?.kind;
        let belt_kind = data.item_kind(&rule.belt)?;
        let mag = data.magazine_stats(belt_kind)?;

        // Collect all carried linkages of this type, spending `id` first and
        // remaining batches in ascending ID order for determinism.
        let mut links: Vec<(u64, u16)> = self
            .items
            .batches()
            .filter(|&(_, b)| b.position.is_none() && b.kind == from)
            .map(|(bid, b)| (bid, b.units()))
            .collect();
        links.sort_by_key(|&(bid, _)| (bid != id, bid));
        let link_total: u32 = links.iter().map(|&(_, c)| u32::from(c)).sum();

        let best_ammo = self
            .items
            .batches()
            .filter(|&(_, b)| b.position.is_none())
            .filter_map(|(bid, b)| {
                let stats = data.ammo_stats(b.kind)?;
                if !mag.accepts_ammo(stats) {
                    return None;
                }
                let rounds = self.loose_rounds(bid)?;
                Some((bid, b.kind, rounds))
            })
            .max_by_key(|&(bid, _, rounds)| (rounds, Reverse(bid)));

        let Some((ammo_id, ammo_kind, ammo_rounds)) = best_ammo else {
            return Some(Err(UseDenial::Empty));
        };
        let qty = u32::from(mag.capacity)
            .min(link_total)
            .min(u32::from(ammo_rounds)) as u16;
        if qty == 0 {
            return Some(Err(UseDenial::Empty));
        }

        let mut next = self.clone();
        next.spend_loose(ammo_id, qty);
        let mut left = qty;
        for (bid, count) in links {
            if left == 0 {
                break;
            }
            let take = left.min(count);
            for _ in 0..take {
                if next.items.weapon == Some(bid) {
                    next.items.equip_weapon(None);
                }
                next.items.worn.remove(bid);
                next.items.consume_one(bid);
            }
            left -= take;
        }
        let Ok(belt_id) = next.insert_items(belt_kind, 1, None) else {
            return Some(Err(UseDenial::NoRoom));
        };
        next.items.ammo.loads.insert(
            belt_id,
            Load {
                ammo: ammo_kind,
                rounds: qty,
            },
        );
        let moves = mag.reload_cost(qty, self.handling_cost(id).unwrap_or(0));
        Some(Ok(Used {
            world: next,
            report: UseReport {
                before: from,
                after: belt_kind,
                moves,
                care: None,
            },
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, world::gates, MapSpec, Point, UseRule, Wave};
    use serde_json::json;

    const HOME: Point = Point { x: 2, y: 2 };

    fn yard(wave: Wave) -> World<'static> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": vec!["....."; 5], "fill_ter": "t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(crate::Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w
    }

    fn slot_of(w: &World<'_>, id: u64, action: &str) -> usize {
        w.item_uses()
            .into_iter()
            .find(|u| u.item == id && u.action.action == action)
            .expect("usable action")
            .slot
    }

    /// Checks every `unpack` item in `data/json` spawns its group contents,
    /// consumes the package, and stays hidden before `gates::ITEMS_PACKAGES`.
    #[test]
    fn all_eight_unpack_items_spawn_group_contents_and_consume_package() {
        let catalog = data();
        let mut items: Vec<_> = catalog
            .item_definitions()
            .filter_map(|def| {
                def.uses
                    .values()
                    .find_map(|a| matches!(a.rule, UseRule::Unpack(_)).then_some(def.id.as_str()))
            })
            .collect();
        items.sort_unstable();
        assert_eq!(items.len(), 8, "expected 8 unpack items, got {items:?}");

        let old = yard(Wave::of_release("0.209.0").unwrap());
        assert!(!old.in_wave(gates::ITEMS_PACKAGES));
        let mut old_w = old;
        let old_id = old_w
            .give_starting_item(catalog.item_kind(items[0]).unwrap())
            .unwrap();
        assert!(old_w
            .item_uses()
            .iter()
            .all(|u| u.item != old_id || u.action.action != "unpack"));

        for id in items {
            let mut w = yard(Wave::CURRENT);
            let kind = catalog.item_kind(id).unwrap();
            let pkg = w.give_starting_item(kind).unwrap();
            let slot = slot_of(&w, pkg, "unpack");
            let report = w.use_item(pkg, slot).unwrap();
            assert_eq!(report.moves, 0, "{id}");
            assert!(w.instance(pkg).is_none(), "{id} must be consumed");
            assert!(
                w.instances().any(|it| it.position == Some(HOME)),
                "{id} must drop group contents at player"
            );
            let snap = w.snapshot().unwrap();
            let mut back = yard(Wave::CURRENT);
            back.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        }
    }

    /// Checks every `ammobelt` recipe in `data/json` assembles a loaded belt
    /// magazine from belt linkages and matching loose ammo, spending exactly
    /// the loaded quantity of each.
    #[test]
    fn all_eight_ammobelt_recipes_assemble_loaded_belts() {
        let catalog = data();
        let mut recipes: Vec<(&str, &str)> = catalog
            .item_definitions()
            .filter_map(|def| {
                def.uses.values().find_map(|a| match &a.rule {
                    UseRule::AmmoBelt(rule) => Some((def.id.as_str(), rule.belt.as_str())),
                    _ => None,
                })
            })
            .collect();
        recipes.sort_unstable();
        assert_eq!(
            recipes.len(),
            8,
            "expected 8 ammobelt recipes, got {recipes:?}"
        );

        for (link_id, belt_id) in recipes {
            let belt_kind = catalog.item_kind(belt_id).unwrap();
            let mag = catalog.magazine_stats(belt_kind).unwrap();
            let ammo_kind = catalog
                .item_ids()
                .filter_map(|id| catalog.item_kind(id))
                .find(|&k| catalog.ammo_stats(k).is_some_and(|a| mag.accepts_ammo(a)))
                .unwrap_or_else(|| panic!("no matching ammo for {belt_id}"));
            let link_kind = catalog.item_kind(link_id).unwrap();

            let mut w = yard(Wave::CURRENT);
            let first = w.give_starting_item(link_kind).unwrap();
            let _ = w.give_starting_item(link_kind).unwrap();
            let _ = w.give_starting_item(link_kind).unwrap();
            let ammo = w.give_starting_item(ammo_kind).unwrap();
            w.items.portions.insert(ammo, 5);

            let slot = slot_of(&w, first, "ammobelt");
            let handling = w.handling_cost(first).unwrap_or(0);
            let report = w.use_item(first, slot).unwrap();
            assert_eq!(report.before, link_kind, "{link_id}");
            assert_eq!(report.after, belt_kind, "{link_id}");
            assert_eq!(report.moves, mag.reload_cost(3, handling), "{link_id}");
            assert_eq!(
                w.instances()
                    .filter(|it| it.position.is_none() && it.kind == link_kind)
                    .count(),
                0,
                "{link_id} linkages must be spent"
            );
            assert_eq!(w.loose_rounds(ammo), Some(2), "{link_id} ammo spent");
            let belt = w
                .instances()
                .find(|it| it.kind == belt_kind)
                .expect("assembled belt");
            let load = w.items.ammo.loads.get(&belt.id).expect("loaded belt");
            assert_eq!(load.ammo, ammo_kind);
            assert_eq!(load.rounds, 3);
        }
    }

    /// Checks that missing or incompatible ammo refuses `ammobelt` atomically
    /// with zero state change, and that older waves omit the action.
    #[test]
    fn ammobelt_refuses_atomically_when_ammo_is_missing_or_wrong() {
        let catalog = data();
        let link_kind = catalog.item_kind("ammolink223").unwrap();
        let wrong_ammo = catalog.item_kind("9mm").unwrap();

        let mut w = yard(Wave::CURRENT);
        let link = w.give_starting_item(link_kind).unwrap();
        let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let entry = w
            .item_uses()
            .into_iter()
            .find(|u| u.item == link && u.action.action == "ammobelt")
            .unwrap();
        assert_eq!(entry.denial, Some(UseDenial::Empty));
        assert!(w.use_item(link, entry.slot).is_err());
        assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), before);

        let ammo = w.give_starting_item(wrong_ammo).unwrap();
        let before_wrong = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(w.use_item(link, entry.slot).is_err());
        assert_eq!(
            serde_json::to_value(w.snapshot().unwrap()).unwrap(),
            before_wrong
        );
        assert_eq!(w.instance(ammo).unwrap().count, 1);

        let mut old = yard(Wave::of_release("0.209.0").unwrap());
        let old_link = old.give_starting_item(link_kind).unwrap();
        assert!(old
            .item_uses()
            .iter()
            .all(|u| u.item != old_link || u.action.action != "ammobelt"));
    }
}
