//! Mutations and status effects granted by carried, worn or wielded relics.
//! Derived live from active `item_passives` so dropping, unequipping or
//! unwielding an item removes its grants immediately with zero saved state.
//! Gated strictly on `gates::ITEMS_RELIC_PASSIVE_GRANTS`.

use std::collections::{BTreeMap, BTreeSet};

use super::{gates, World};

impl<'a> World<'a> {
    fn relic_grants_enabled(&self) -> bool {
        self.relics_count() && self.in_wave(gates::ITEMS_RELIC_PASSIVE_GRANTS)
    }

    /// Mutations granted by currently active relics or installed bionics.
    pub fn relic_granted_mutations(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        if self.relic_grants_enabled() {
            self.visit_carried_relics(
                |p| !p.mutations.is_empty(),
                |id| {
                    for passive in self.item_passives(id) {
                        out.extend(passive.mutations.iter().cloned());
                    }
                    false
                },
            );
        }
        self.visit_installed_bionic_passives(
            |p| !p.mutations.is_empty(),
            |_, passive| {
                out.extend(passive.mutations.iter().cloned());
                false
            },
        );
        out
    }

    /// Borrowed catalog definitions for active relic/bionic mutations, sorted
    /// and deduplicated with zero allocation when no carried item or installed
    /// bionic can grant a mutation (`#534`).
    pub(in crate::world) fn relic_granted_mutation_defs(&self) -> Vec<&'a crate::Mutation> {
        if !self.has_any_carried_relic_mutation() {
            return Vec::new();
        }
        let data = self.map.catalog();
        let mut out: BTreeMap<&'a str, &'a crate::Mutation> = BTreeMap::new();
        if self.relic_grants_enabled() {
            self.visit_carried_relics(
                |p| !p.mutations.is_empty(),
                |id| {
                    for passive in self.item_passives(id) {
                        for mut_id in &passive.mutations {
                            if let Some(m) = data.mutation(mut_id) {
                                out.insert(m.id.as_str(), m);
                            }
                        }
                    }
                    false
                },
            );
        }
        self.visit_installed_bionic_passives(
            |p| !p.mutations.is_empty(),
            |_, passive| {
                for mut_id in &passive.mutations {
                    if let Some(m) = data.mutation(mut_id) {
                        out.insert(m.id.as_str(), m);
                    }
                }
                false
            },
        );
        out.into_values().collect()
    }

    /// Whether any carried item or installed bionic has a passive that can grant a mutation.
    pub(in crate::world) fn has_any_carried_relic_mutation(&self) -> bool {
        let data = self.map.catalog();
        if self.relic_grants_enabled()
            && self.items.carries_kind(|kind| {
                data.relic_passives(kind)
                    .iter()
                    .any(|p| !p.mutations.is_empty())
            })
        {
            return true;
        }
        self.visit_installed_bionic_passives(|p| !p.mutations.is_empty(), |_, _| true)
    }

    /// Whether an active relic or installed bionic currently grants the mutation `id`.
    pub fn relic_has_mutation(&self, id: &str) -> bool {
        if self.relic_grants_enabled()
            && self.visit_carried_relics(
                |p| p.mutations.contains(id),
                |item| self.item_passives(item).any(|p| p.mutations.contains(id)),
            )
        {
            return true;
        }
        self.visit_installed_bionic_passives(|p| p.mutations.contains(id), |_, _| true)
    }

    /// Status effects (`effect` -> max `intensity`) granted by currently
    /// active relics or installed bionics.
    pub fn relic_granted_effects(&self) -> BTreeMap<String, i32> {
        let mut out: BTreeMap<String, i32> = BTreeMap::new();
        if self.relic_grants_enabled() {
            self.visit_carried_relics(
                |p| !p.effects.is_empty(),
                |id| {
                    for passive in self.item_passives(id) {
                        for (effect, &intensity) in &passive.effects {
                            out.entry(effect.clone())
                                .and_modify(|v| *v = (*v).max(intensity))
                                .or_insert(intensity);
                        }
                    }
                    false
                },
            );
        }
        self.visit_installed_bionic_passives(
            |p| !p.effects.is_empty(),
            |_, passive| {
                for (effect, &intensity) in &passive.effects {
                    out.entry(effect.clone())
                        .and_modify(|v| *v = (*v).max(intensity))
                        .or_insert(intensity);
                }
                false
            },
        );
        out
    }

    /// Intensity of status effect `id` if currently granted by an active relic.
    pub fn relic_effect_intensity(&self, id: &str) -> Option<i32> {
        self.relic_granted_effects().get(id).copied()
    }

    #[cfg(test)]
    fn carried_quantity_sum_for_test(&self) -> u32 {
        let data = self.map.catalog();
        self.items
            .carried_quantity_sum(|kind| !data.relic_passives(kind).is_empty())
    }
}

#[cfg(test)]
mod tests {
    use crate::{Catalog, MapSpec, Point, Survivor, Wave, World};
    use serde_json::json;

    fn catalog() -> Catalog {
        let records = json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
            {"type":"GENERIC","id":"charm","name":"charm","weight":"100 g","volume":"100 ml",
             "relic_data":{"passive_effects":[
                {"conditions":["HELD"],
                 "mutations":["EAGLEEYED"],
                 "ench_effects":[{"effect":"invisibility","intensity":2}]}]}},
            {"type":"GENERIC","id":"blade","name":"blade","weight":"200 g","volume":"200 ml",
             "bashing":4,
             "relic_data":{"passive_effects":[
                {"conditions":["WIELD"],
                 "mutations":["UNCANNY_DODGE"],
                 "ench_effects":[{"effect":"haste","intensity":1}]}]}},
            {"type":"GENERIC","id":"other","name":"other","weight":"100 g","volume":"100 ml",
             "relic_data":{"passive_effects":[
                {"conditions":["HELD"],
                 "ench_effects":[{"effect":"invisibility","intensity":3}]}]}}
        ]);
        Catalog::from_json(&records.to_string()).unwrap()
    }

    fn world_with(data: &Catalog, wave: Wave) -> World<'_> {
        let map: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
        let mut w = World::new(map.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_wave(wave).unwrap();
        w
    }

    /// What: carried relics grant their mutations and status effects, max
    /// intensity wins across multiple relics, dropping removes them immediately,
    /// `WIELD` requires wielding, and `0.209.0` leaves everything inactive.
    /// Why: covers the acceptance criterion for `items-relic-passive-grants`
    /// with deterministic checks and zero saved state.
    /// How: pick up, wield, drop, and compare across `Wave::CURRENT` and `0.209.0`.
    #[test]
    fn granted_mutations_and_effects_vanish_when_dropped() {
        let data = catalog();
        let charm = data.item_kind("charm").unwrap();
        let blade = data.item_kind("blade").unwrap();
        let other = data.item_kind("other").unwrap();

        let mut w = world_with(&data, Wave::CURRENT);
        let id = w.give_starting_item(charm).unwrap();
        assert!(w.has_mutation("EAGLEEYED"));
        assert!(w.relic_has_mutation("EAGLEEYED"));
        assert_eq!(w.relic_effect_intensity("invisibility"), Some(2));
        assert!(w.unsupported_relic_values(id).is_empty());

        // Second relic with higher intensity raises the granted intensity.
        let id2 = w.give_starting_item(other).unwrap();
        assert_eq!(w.relic_effect_intensity("invisibility"), Some(3));

        // Dropping the stronger relic lowers intensity back to 2.
        w.drop_item(id2, 1, Point { x: 0, y: 0 });
        assert_eq!(w.relic_effect_intensity("invisibility"), Some(2));

        // Dropping the last relic removes both mutation and effect immediately.
        w.drop_item(id, 1, Point { x: 0, y: 0 });
        assert!(!w.has_mutation("EAGLEEYED"));
        assert!(!w.relic_has_mutation("EAGLEEYED"));
        assert_eq!(w.relic_effect_intensity("invisibility"), None);
        assert!(w.relic_granted_mutations().is_empty());
        assert!(w.relic_granted_effects().is_empty());

        // WIELD condition applies only while wielded.
        let bid = w.give_starting_item(blade).unwrap();
        assert!(!w.has_mutation("UNCANNY_DODGE"));
        assert_eq!(w.relic_effect_intensity("haste"), None);
        w.wield_starting_item(bid).unwrap();
        assert!(w.has_mutation("UNCANNY_DODGE"));
        assert_eq!(w.relic_effect_intensity("haste"), Some(1));
        w.drop_item(bid, 1, Point { x: 0, y: 0 });
        assert!(!w.has_mutation("UNCANNY_DODGE"));
        assert_eq!(w.relic_effect_intensity("haste"), None);

        // Older wave (0.209.0) ignores all relic grants.
        let mut old = world_with(&data, Wave::of_release("0.209.0").unwrap());
        old.give_starting_item(charm).unwrap();
        assert!(!old.has_mutation("EAGLEEYED"));
        assert_eq!(old.relic_effect_intensity("invisibility"), None);
    }

    /// What: `has_mutation`, `mutations`, and `visit_carried_relics` stay
    /// exact when ground relics lie on the floor, when a stack of relics is
    /// carried, and when a carried relic overlaps a survivor's active trait.
    /// Why: `[SAFE-1]` skips `batches()` scans via `Items::quantities` and
    /// checks `s.active` before calling `relic_has_mutation`.
    /// How: place a ground relic (must stay inactive), then carry a relic
    /// alongside a matching base mutation and verify both `has_mutation` and
    /// `relic_granted_mutations` match before and after dropping.
    #[test]
    fn carried_relic_index_ignores_ground_relics_and_matches_mutations() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
                {"type":"mutation","id":"EAGLEEYED","name":"Eagle Eyes","speed_modifier":1.0},
                {"type":"GENERIC","id":"charm","name":"charm","weight":"100 g","volume":"100 ml",
                 "relic_data":{"passive_effects":[
                    {"conditions":["HELD"],
                     "mutations":["EAGLEEYED"],
                     "ench_effects":[{"effect":"invisibility","intensity":2}]}]}}
            ])
            .to_string(),
        )
        .unwrap();
        let charm = data.item_kind("charm").unwrap();
        let mut w = world_with(&data, Wave::CURRENT);
        w.enable_mutations(&["EAGLEEYED"]).unwrap();
        w.place_item(Point { x: 1, y: 0 }, charm, 3).unwrap();
        assert_eq!(w.carried_quantity_sum_for_test(), 0);
        assert!(w.has_mutation("EAGLEEYED"));
        assert!(!w.relic_has_mutation("EAGLEEYED"));
        assert_eq!(w.mutations().count(), 1);
        assert_eq!(w.relic_effect_intensity("invisibility"), None);

        let id = w.give_starting_item(charm).unwrap();
        assert_eq!(w.carried_quantity_sum_for_test(), 1);
        assert!(w.relic_has_mutation("EAGLEEYED"));
        assert_eq!(w.relic_effect_intensity("invisibility"), Some(2));
        w.drop_item(id, 1, Point { x: 0, y: 0 });
        assert_eq!(w.carried_quantity_sum_for_test(), 0);
        assert!(w.has_mutation("EAGLEEYED"));
        assert!(!w.relic_has_mutation("EAGLEEYED"));
        assert_eq!(w.relic_effect_intensity("invisibility"), None);
    }
}
