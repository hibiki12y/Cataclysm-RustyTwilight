//! BN `delayed_transform_iuse`: waits until the item is at least
//! `transform_age` turns old, then runs the regular `transform` rule.

use super::{UseDenial, Used, World};
use crate::{catalog::DelayedTransform, world::gates, MOVES_PER_TURN};

impl<'a> World<'a> {
    /// BN `delayed_transform_iuse::time_to_do` in whole turns (seconds).
    fn delayed_time_left(&self, id: u64, rule: &DelayedTransform) -> Option<i64> {
        let (_, batch) = self.items.batch(id)?;
        let age_moves = (i128::from(self.elapsed_moves) - batch.born_at).max(0);
        let age_turns = age_moves / i128::from(MOVES_PER_TURN);
        Some(i64::from(rule.transform_age) - age_turns as i64)
    }

    /// BN `delayed_transform_iuse::use`: refuses with [`UseDenial::NotReady`]
    /// while the item is younger than `transform_age` turns; otherwise
    /// delegates directly to [`World::transform`].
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
        self.transform(id, &rule.change, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Catalog, MapSpec, Outcome, Point, Survivor, UseRule, Wave};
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

    /// Checks: all 25 BN `delayed_transform` items load with valid targets,
    /// refuse with `UseDenial::NotReady(1)` one turn before `transform_age`,
    /// and pass the age gate at `transform_age`. Why: I06:furnaces.delayed
    /// requires exact timing parity across all 25 BN items. How: iterate every
    /// item with `UseRule::DelayedTransform` in `data/json` and test at
    /// `transform_age - 1` and `transform_age`.
    #[test]
    fn all_25_bn_delayed_transform_items_wait_their_age() {
        let cat = data();
        let items: Vec<_> = cat
            .item_definitions()
            .filter_map(|def| {
                def.uses.values().find_map(|action| match &action.rule {
                    UseRule::DelayedTransform(rule) => Some((def.id.as_str(), (**rule).clone())),
                    _ => None,
                })
            })
            .collect();
        assert_eq!(items.len(), 25, "expected 25 delayed_transform items");

        for (id, rule) in items {
            let mut w = world(Wave::CURRENT);
            let item = give(&mut w, id);
            let young_born = i128::from(w.elapsed_moves)
                - i128::from((rule.transform_age - 1).max(0)) * i128::from(MOVES_PER_TURN);
            w.items.isolate(item).born_at = young_born;
            if rule.transform_age > 0 {
                assert_eq!(
                    w.delayed_transform(item, &rule)
                        .map(|r| r.map(|u| u.report)),
                    Some(Err(UseDenial::NotReady(1))),
                    "{id} one turn early"
                );
            }

            let ripe_born = i128::from(w.elapsed_moves)
                - i128::from(rule.transform_age.max(0)) * i128::from(MOVES_PER_TURN);
            w.items.isolate(item).born_at = ripe_born;
            assert_ne!(
                w.delayed_transform(item, &rule)
                    .map(|r| r.map(|u| u.report)),
                Some(Err(UseDenial::NotReady(1))),
                "{id} at transform_age"
            );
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
        assert!(w
            .item_uses()
            .into_iter()
            .all(|u| u.item != hide || u.action.action != "delayed_transform"));
    }
}
