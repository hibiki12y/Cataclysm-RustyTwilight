//! Pure-Rust port of `data/json/lua/traits/wool_allergy.lua` (`L04:traits`).
//! Characters with `WOOLALLERGY` cannot wear items made of `wool` or flagged
//! `wooled` (`WOOLED`), even when built without the `lua` feature.

use super::World;
use crate::world::gates;
use crate::{Item, ItemDefinition};

/// Whether an item definition is woolen per `wool_allergy.lua`.
pub(in crate::world) fn is_woolen(def: &ItemDefinition) -> bool {
    def.flags.contains("wooled") || def.flags.contains("WOOLED") || def.materials.contains("wool")
}

impl World<'_> {
    /// Whether `WOOLALLERGY` prevents wearing `item` under `gates::LUA_CORE_TRAITS`.
    pub(in crate::world) fn wool_allergy_blocks(&self, item: Item) -> bool {
        if !self.in_wave(gates::LUA_CORE_TRAITS) || !self.has_mutation("WOOLALLERGY") {
            return false;
        }
        self.item_definition(item).is_some_and(is_woolen)
    }
}

#[cfg(test)]
mod tests {
    use crate::{Action, Catalog, MapSpec, Outcome, Point, Survivor, Wave, World};
    use serde_json::json;

    fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    fn catalog() -> Catalog {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"mutation","id":"WOOLALLERGY","name":"Wool Allergy","points":-1,"description":"Allergic to wool.",
             "valid":true},
            {"type":"ARMOR","id":"wool_sweater","name":"wool sweater","symbol":"[","weight":"300 g","volume":"500 ml",
             "material":["wool"],"covers":["torso"],"coverage":80,"material_thickness":2},
            {"type":"ARMOR","id":"wooled_coat","name":"wooled coat","symbol":"[","weight":"400 g","volume":"600 ml",
             "material":["cotton"],"flags":["wooled"],"covers":["torso"],"coverage":80,"material_thickness":2},
            {"type":"ARMOR","id":"cotton_shirt","name":"cotton shirt","symbol":"[","weight":"200 g","volume":"400 ml",
             "material":["cotton"],"covers":["torso"],"coverage":80,"material_thickness":1},
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    }

    fn world(data: &Catalog, wave: Wave, allergic: bool) -> World<'_> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["....."; 5],
            "fill_ter": "t_floor",
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), at(0, 0)).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        let traits: &[&str] = if allergic { &["WOOLALLERGY"] } else { &[] };
        w.enable_mutations(traits).unwrap();
        w
    }

    /// Checks that `WOOLALLERGY` blocks wearing wool and `wooled` garments,
    /// allows cotton garments, and allows non-allergic survivors to wear wool.
    #[test]
    fn wool_allergy_blocks_only_woolen_garments_for_allergic_survivors() {
        let data = catalog();
        let mut w = world(&data, Wave::CURRENT, true);
        let wool = w.place_single_by_id(at(1, 0), "wool_sweater").unwrap();
        let wooled = w.place_single_by_id(at(1, 0), "wooled_coat").unwrap();
        let cotton = w.place_single_by_id(at(1, 0), "cotton_shirt").unwrap();
        w.apply(Action::Pickup(wool));
        w.apply(Action::Pickup(wooled));
        w.apply(Action::Pickup(cotton));
        let cotton_kind = data.item_kind("cotton_shirt").unwrap();
        let wool_kind = data.item_kind("wool_sweater").unwrap();
        assert!(w.armor_stats(cotton_kind).is_some());
        assert_eq!(w.gear_change(wool), Outcome::Blocked);
        assert_eq!(w.gear_change(wooled), Outcome::Blocked);
        assert_eq!(w.gear_change(cotton), Outcome::Worn(cotton_kind));

        // Non-allergic survivor wears wool freely.
        let mut ok = world(&data, Wave::CURRENT, false);
        let wool2 = ok.place_single_by_id(at(1, 0), "wool_sweater").unwrap();
        ok.apply(Action::Pickup(wool2));
        assert_eq!(ok.gear_change(wool2), Outcome::Worn(wool_kind));

        // Earlier wave disables wool allergy.
        let earlier = Wave::of_release("0.209.0").unwrap();
        let mut old = world(&data, earlier, true);
        let wool3 = old.place_single_by_id(at(1, 0), "wool_sweater").unwrap();
        old.apply(Action::Pickup(wool3));
        assert_eq!(old.gear_change(wool3), Outcome::Worn(wool_kind));
    }
}
