//! BN `delayed_transform_iuse`: waits until the item is at least
//! `transform_age` turns old, then changes it when the survivor uses it.

use super::{UseDenial, Used, World};
use crate::{catalog::DelayedTransform, world::gates, Item, Transform, UseRule, MOVES_PER_TURN};

impl<'a> World<'a> {
    /// Nonperishable products with a delay need a birthday even in games
    /// without hunger. Perishable food already has its own clock.
    pub(in crate::world::items) fn tracks_transform_age(&self, kind: Item) -> bool {
        self.in_wave(gates::ITEMS_FURNACES_DELAYED)
            && self.map.catalog().food_stats(kind).is_none()
            && self.uses_of(kind).is_some_and(|uses| {
                uses.values()
                    .any(|action| matches!(action.rule, UseRule::DelayedTransform(_)))
            })
    }

    /// BN `delayed_transform_iuse::time_to_do` in whole turns (seconds).
    fn delayed_time_left(&self, id: u64, rule: &DelayedTransform) -> Option<i64> {
        let (_, batch) = self.items.batch(id)?;
        let age_moves = (i128::from(self.elapsed_moves) - batch.born_at).max(0);
        let age_turns = age_moves / i128::from(MOVES_PER_TURN);
        Some(i64::from(rule.transform_age) - age_turns as i64)
    }

    /// A sealed batch turns into its vessel. Only the food gets a new id.
    fn harvest_vessel(&self, from: Item, rule: &Transform) -> Option<Item> {
        let data = self.map.catalog();
        let food = data.item_kind(&rule.target)?;
        let def = self.item_definition(food)?;
        if !self.in_wave(gates::ITEMS_NESTED_STORAGE_CORE)
            || def.liquid
            || !def.count_by_charges
            || def.default_charges == 0
            || def.kind != "COMESTIBLE"
            || data.food_stats(food)?.drink
            || !(1..=u32::from(u16::MAX)).contains(&rule.target_charges?)
            || rule.target_ammo.is_some()
            || !rule.random_charges.is_empty()
            || rule.active
            || rule.set_timer
            || rule.countdown != 0
        {
            return None;
        }
        // The yield belongs to the new food. Validate the vessel separately.
        let mut vessel = rule.clone();
        vessel.target = vessel.container.take()?;
        vessel.target_charges = None;
        let to = self.transform_target(from, &vessel)?;
        let host = self.item_definition(to)?;
        (host.kind == "CONTAINER" && host.container.is_some()).then_some(to)
    }

    /// BN counts starters by charges, but each is a single solid ingredient
    /// with no separate food state. Maturing it changes only its type.
    fn mature_ingredient(&self, id: u64, change: &Transform) -> Option<Item> {
        if change.container.is_some()
            || change.target_ammo.is_some()
            || change.target_charges.is_some()
            || !change.random_charges.is_empty()
            || change.active
            || change.set_timer
            || change.countdown != 0
            || self.pack_charges(id) != Some(1)
        {
            return None;
        }
        let data = self.map.catalog();
        let from = self.items.batch(id)?.1.kind;
        let to = data.item_kind(&change.target)?;
        for kind in [from, to] {
            let def = self.item_definition(kind)?;
            if def.kind != "COMESTIBLE"
                || !def.count_by_charges
                || def.default_charges != 1
                || def.liquid
                || def.battery.is_some()
                || data.food_stats(kind).is_some()
            {
                return None;
            }
        }
        Some(to)
    }

    /// BN `delayed_transform_iuse::use`: refuse the change until the item
    /// has reached its required age.
    pub(super) fn delayed_transform(
        &self,
        id: u64,
        rule: &DelayedTransform,
    ) -> Option<Result<Used<'a>, UseDenial>> {
        if !self.in_wave(gates::ITEMS_FURNACES_DELAYED) {
            return None;
        }
        let left = self.delayed_time_left(id, rule)?;
        if left > 0 {
            return Some(Err(UseDenial::NotReady(
                left.min(i64::from(u32::MAX)) as u32
            )));
        }
        if rule.change.container.is_some() {
            let from = self.items.batch(id)?.1.kind;
            let to = self.harvest_vessel(from, &rule.change)?;
            if self.holds_items(id) {
                return Some(Err(UseDenial::KeepsState));
            }
            return self.transform_into(id, to, &rule.change, None);
        }
        if let Some(to) = self.mature_ingredient(id, &rule.change) {
            return self.transform_into(id, to, &rule.change, None);
        }
        self.transform(id, &rule.change, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Catalog, MapSpec, Outcome, Point, Survivor, Wave};
    use serde_json::json;
    use std::{path::Path, sync::OnceLock};

    const HERE: Point = Point { x: 1, y: 0 };
    const BESIDE: Point = Point { x: 2, y: 0 };

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    fn world(wave: Wave) -> World<'static> {
        let cat = data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": ["............"], "fill_ter": "t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(cat).unwrap(), HERE).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(cat)).unwrap();
        w
    }

    fn give(w: &mut World<'_>, id: &str) -> u64 {
        let item = w.place_single_by_id(BESIDE, id).unwrap();
        let outcome = w.apply(Action::Pickup(item));
        assert!(
            matches!(
                outcome,
                Outcome::PickedUp(_) | Outcome::Wielded(_) | Outcome::Worn(_)
            ),
            "{id}: {outcome:?}"
        );
        item
    }

    fn reload(w: &World, blank: &World<'static>) -> World<'static> {
        let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
        let mut next = blank.clone();
        next.restore_snapshot(&serde_json::from_slice(&saved).unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(
            serde_json::to_vec(&next.snapshot().unwrap()).unwrap(),
            saved
        );
        next
    }

    /// The timer uses age in whole seconds. Advance each of BN's delayed
    /// items to one second short and then to the exact deadline.
    #[test]
    fn all_25_bn_delayed_transform_items_wait_their_age() {
        let mut count = 0;
        let blank = world(Wave::CURRENT);
        for def in data().item_definitions() {
            for action in def.uses.values() {
                let UseRule::DelayedTransform(rule) = &action.rule else {
                    continue;
                };
                count += 1;
                let mut w = blank.clone();
                let item = w
                    .give_starting_item(data().item_kind(&def.id).unwrap())
                    .unwrap();
                let age = u32::try_from(rule.transform_age).unwrap();
                w.advance_time((age - 1) * MOVES_PER_TURN).unwrap();
                assert!(
                    matches!(
                        w.delayed_transform(item, rule),
                        Some(Err(UseDenial::NotReady(1)))
                    ),
                    "{}",
                    def.id
                );
                w.advance_time(MOVES_PER_TURN).unwrap();
                assert_eq!(w.delayed_time_left(item, rule), Some(0), "{}", def.id);
            }
        }
        assert_eq!(count, 25);
    }

    /// BN gives a finished tray 20 servings even when its label reads 20/16.
    /// Use the menu at the deadline, save the filled vessel, unload it once
    /// and count actual servings across CRT's packs after another reload.
    #[test]
    fn delayed_food_keeps_its_vessel_and_every_serving_across_saves() {
        for (from, seconds, vessel, food, servings) in [
            ("drying_fruit", 21600, "dehydrator_tray", "dry_fruit", 20),
            ("drying_fish", 21600, "dehydrator_tray", "dry_fish", 20),
            ("drying_meat", 21600, "dehydrator_tray", "dry_meat", 20),
            (
                "drying_taint",
                21600,
                "dehydrator_tray",
                "dry_meat_tainted",
                20,
            ),
            ("drying_veg", 21600, "dehydrator_tray", "dry_veggy", 20),
            ("flask_yeast", 43200, "flask_glass", "yeast", 10),
            ("jar_yeast", 86400, "jar_glass", "yeast", 10),
            ("clay_yeast", 86400, "bowl_clay", "yeast", 10),
            ("jar_3l_glass_yeast", 259200, "jar_3l_glass", "yeast", 60),
            ("wild_yeast", 259200, "jar_glass", "yeast", 2),
            ("wild_clay_yeast", 259200, "bowl_clay", "yeast", 2),
            ("kimchi_hydria", 86400, "clay_hydria", "kimchi", 400),
        ] {
            let mut blank = world(Wave::CURRENT);
            let tray = vessel == "dehydrator_tray";
            if tray {
                blank.enable_needs().unwrap();
            }
            let mut w = blank.clone();
            let source = data().item_kind(from).unwrap();
            let id = w.give_starting_item(source).unwrap();
            let born = w.items.batch(id).unwrap().1.born_at;
            w.advance_time((seconds - 1) * MOVES_PER_TURN).unwrap();
            let first = w
                .item_uses()
                .into_iter()
                .find(|row| row.item == id)
                .unwrap();
            assert_eq!(first.denial, Some(UseDenial::NotReady(1)), "{from}");
            let slot = first.slot;
            assert!(w.use_item(id, slot).is_err());
            assert_eq!(w.instance(id).unwrap().kind, source);
            assert!(!w.holds_items(id));
            let mut w = reload(&w, &blank);
            w.advance_time(MOVES_PER_TURN).unwrap();
            let harvest = i128::from(w.elapsed_moves());
            let listed = w
                .item_uses()
                .into_iter()
                .any(|row| row.item == id && row.slot == slot && row.denial.is_none());
            assert!(listed, "{from} missing or refused at the deadline");
            let report = w.use_item(id, slot).unwrap();
            let holder = data().item_kind(vessel).unwrap();
            let product = data().item_kind(food).unwrap();
            assert!(w.can_become(source, holder), "{from}");
            assert!(!w.can_become(source, product), "{from}");
            assert_eq!(
                (report.before, report.after, report.moves),
                (source, holder, 50),
                "{from}"
            );
            let mut w = reload(&w, &blank);
            assert_eq!(w.instance(id).unwrap().kind, holder);
            assert_eq!(w.items.batch(id).unwrap().1.born_at, born);
            assert_eq!(w.instances().count(), 1, "{from}");
            assert!(w.nested(id).all(|it| it.kind == product && it.depth == 1));
            if tray {
                let ml = if food == "dry_fruit" { 2000 } else { 2500 };
                assert_eq!(w.container_room(id), Some((ml, 2000)), "{from}");
                for it in w.nested(id) {
                    assert_eq!(w.items.nested.get(it.id).unwrap().born_at, harvest);
                }
            }
            assert!(w.use_item(id, slot).is_err());
            let preview = w.empty_preview(id).unwrap();
            assert_eq!(w.empty_container(id).unwrap(), preview);
            assert!(w.empty_container(id).is_err());
            let w = reload(&w, &blank);
            assert_eq!(w.instance(id).unwrap().kind, holder);
            assert_eq!(w.count(holder), 1);
            assert!(!w.holds_items(id));
            let total: u32 = w
                .instances()
                .filter(|it| it.kind == product)
                .map(|it| u32::from(w.pack_charges(it.id).unwrap()))
                .sum();
            assert_eq!(total, servings, "{from}");
        }
    }

    /// A delayed recipe cannot create an invalid package or lose its input on
    /// overflow. Change one field at a time and exhaust the next object id.
    #[test]
    fn delayed_food_rejects_invalid_recipes_and_rolls_back_a_partial_harvest() {
        let mut w = world(Wave::CURRENT);
        let from = data().item_kind("drying_fruit").unwrap();
        let id = w.give_starting_item(from).unwrap();
        w.advance_time(21600 * MOVES_PER_TURN).unwrap();
        let action = &data().item_definition("drying_fruit").unwrap().uses["delayed_transform"];
        let UseRule::DelayedTransform(rule) = &action.rule else {
            panic!("missing timer")
        };
        assert!(w.transform_target(from, &rule.change).is_none());
        for (vessel, food, charges) in [
            ("rock", "dry_fruit", Some(20)),
            ("dehydrator_tray", "water", Some(20)),
            ("dehydrator_tray", "rock", Some(20)),
            ("dehydrator_tray", "dry_fruit", None),
            ("dehydrator_tray", "dry_fruit", Some(0)),
            (
                "dehydrator_tray",
                "dry_fruit",
                Some(u32::from(u16::MAX) + 1),
            ),
        ] {
            let mut bad = rule.clone();
            bad.change.container = Some(vessel.into());
            bad.change.target = food.into();
            bad.change.target_charges = charges;
            assert!(w.delayed_transform(id, &bad).is_none());
        }
        let mut full = w.clone();
        let stone = full.place_single_by_id(BESIDE, "rock").unwrap();
        full.nest(stone, id);
        assert!(matches!(
            full.delayed_transform(id, rule),
            Some(Err(UseDenial::KeepsState))
        ));
        assert_eq!(full.nested(id).next().unwrap().id, stone);
        w.items.last_id = u64::MAX - 1;
        assert!(matches!(
            w.delayed_transform(id, rule),
            Some(Err(UseDenial::KeepsState))
        ));
        assert!(w.use_item(id, 0).is_err());
        assert_eq!(w.items.last_id, u64::MAX - 1);
        assert_eq!(w.instance(id).unwrap().kind, from);
        assert_eq!(w.instances().count(), 1);
        assert!(!w.holds_items(id));
    }

    /// A nonfood timer must survive a save and end when the type changes.
    /// Make a brick late, use it on the last turn and reload both stages.
    #[test]
    fn a_crafted_brick_keeps_only_its_own_wait() {
        let mut w = world(Wave::CURRENT);
        w.advance_time(110_000 * MOVES_PER_TURN).unwrap();
        let mut out = Vec::new();
        w.make_product("soft_adobe_brick", 1, BESIDE, None, &mut out)
            .unwrap();
        let id = out[0];
        let made = w.elapsed_moves();
        w.apply(Action::Pickup(id));
        let elapsed = (w.elapsed_moves() - made) as u32;
        w.advance_time(100_799 * MOVES_PER_TURN - elapsed).unwrap();
        let mut resumed = world(Wave::CURRENT);
        resumed
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        let action = resumed
            .item_uses()
            .into_iter()
            .find(|u| u.item == id)
            .unwrap();
        assert_eq!(action.denial, Some(UseDenial::NotReady(1)));
        resumed.advance_time(MOVES_PER_TURN).unwrap();
        let used = resumed.use_item(id, action.slot).unwrap();
        assert_eq!(resumed.item_id(used.after), "adobe_brick");
        let mut w = world(Wave::CURRENT);
        w.restore_snapshot(&resumed.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(w.instance(id).unwrap().kind, used.after);
        assert_eq!(w.items.batch(id).unwrap().1.born_at, 0);
    }

    /// Delayed items only accept a birthday within the campaign. Try a
    /// negative one, a future one and one on an unrelated object.
    #[test]
    fn crafting_delays_do_not_allow_arbitrary_birthdays() {
        for (name, time) in [
            ("soft_adobe_brick", -1),
            ("soft_adobe_brick", 101),
            ("rock", 1),
        ] {
            let mut w = world(Wave::CURRENT);
            let id = w
                .give_starting_item(data().item_kind(name).unwrap())
                .unwrap();
            w.advance_time(100).unwrap();
            w.items.isolate(id).born_at = time;
            let mut resumed = world(Wave::CURRENT);
            assert!(resumed
                .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
                .is_err());
        }
    }

    /// Checks: released wave `0.209.0` hides `delayed_transform` from
    /// `item_uses()`. Why: new rules must stay behind
    /// `gates::ITEMS_FURNACES_DELAYED`. How: place `tanning_hide` in a
    /// `0.209.0` world and verify no `delayed_transform` action is listed.
    #[test]
    fn released_wave_hides_delayed_transform() {
        let mut w = world(Wave::of_release("0.209.0").unwrap());
        let hide = give(&mut w, "tanning_hide");
        let tray = give(&mut w, "drying_fruit");
        w.advance_time(28800 * MOVES_PER_TURN).unwrap();
        assert!(w
            .item_uses()
            .into_iter()
            .all(|u| ![hide, tray].contains(&u.item) || u.action.action != "delayed_transform"));
        assert!(w.use_item(tray, 0).is_err());
        assert!(!w.holds_items(tray));
    }

    /// A starter can be used as soon as it matures, even after a reload.
    /// Wait with two starters and check that only the selected one changes.
    #[test]
    fn sourdough_matures_in_place_after_the_last_second() {
        let ripe = data().item_kind("sourdough_starter_uncovered").unwrap();
        for (name, seconds) in [
            ("sourdough_young_uncovered", 200_000),
            ("sourdough_split_uncovered", 180_000),
        ] {
            let young = data().item_kind(name).unwrap();
            let mut w = world(Wave::CURRENT);
            let other = w.give_starting_item(young).unwrap();
            let id = w.give_starting_item(young).unwrap();
            w.advance_time((seconds - 1) * MOVES_PER_TURN).unwrap();
            let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
            let early = w.item_uses().into_iter().find(|u| u.item == id).unwrap();
            assert_eq!(early.denial, Some(UseDenial::NotReady(1)));
            assert!(w.use_item(id, early.slot).is_err());
            assert_eq!(serde_json::to_vec(&w.snapshot().unwrap()).unwrap(), before);
            w.advance_time(MOVES_PER_TURN).unwrap();

            let mut resumed = world(Wave::CURRENT);
            resumed
                .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
                .unwrap();
            let ready = resumed.item_uses().into_iter().find(|u| u.item == id);
            let ready = ready.unwrap_or_else(|| panic!("{name} lost its action at maturity"));
            assert_eq!(ready.denial, None);
            let report = resumed.use_item(id, ready.slot).unwrap();
            assert_eq!(
                (report.before, report.after, report.moves),
                (young, ripe, 50)
            );
            assert!(resumed.use_item(id, ready.slot).is_err());
            let mut w = world(Wave::CURRENT);
            w.restore_snapshot(&resumed.snapshot().unwrap(), |_| unreachable!())
                .unwrap();
            assert_eq!(w.instance(id).unwrap().kind, ripe);
            assert_eq!(w.instance(other).unwrap().kind, young);
            assert_eq!(w.pack_charges(id), Some(1));
            assert_eq!(w.pack_charges(other), Some(1));
        }
    }

    /// A starter must not enable ordinary transforms of charged items.
    /// Try the same change without its timer and with altered yields.
    #[test]
    fn sourdough_only_allows_a_single_delayed_ingredient() {
        let kind = data().item_kind("sourdough_young_uncovered").unwrap();
        let mut w = world(Wave::CURRENT);
        let id = w.give_starting_item(kind).unwrap();
        let action = w
            .item_definition(kind)
            .unwrap()
            .uses
            .values()
            .next()
            .unwrap();
        let UseRule::DelayedTransform(rule) = &action.rule else {
            panic!("starter must have an age gate");
        };
        let mut change = rule.change.clone();
        assert!(w.transform(id, &change, None).is_none());
        change.target_charges = Some(2);
        assert!(w.mature_ingredient(id, &change).is_none());
        change.target_charges = None;
        for target in ["water", "dry_fruit", "yeast"] {
            change.target = target.to_string();
            assert!(w.mature_ingredient(id, &change).is_none());
        }
        let mut old = world(Wave::of_release("0.209.0").unwrap());
        let id = old.give_starting_item(kind).unwrap();
        old.advance_time(200_000 * MOVES_PER_TURN).unwrap();
        assert!(old.item_uses().iter().all(|u| u.item != id));
        assert!(old.use_item(id, 0).is_err());
        assert_eq!(old.instance(id).unwrap().kind, kind);
    }
}
