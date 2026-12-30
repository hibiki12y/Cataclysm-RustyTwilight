//! Food heating and thawing with `HOTPLATE`, `HEAT_FOOD`, and `HEATPACK`.
//!
//! Matches BN `src/iuse.cpp:toggle_heats_food`, `src/item_factory.cpp` legacy
//! heating conversion, and `src/consumption.cpp:find_food_heater`.
//!
//! - `HOTPLATE` and `HEATPACK` toggle the per-item `heats_food` flag (0 moves).
//! - `HEAT_FOOD` needs no toggle; it works whenever a fire is in reach and
//!   consumes nothing.
//! - As BN, nothing heats a food item by itself: eating `EATEN_HOT` food takes
//!   the first heater of `find_food_heater`.

use super::{
    super::{super::gates, Item, World},
    UseDenial, UseReport, Used,
};

/// Heat source selected for warming food, in BN `find_food_heater` priority order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Heater {
    /// Carried `HEAT_FOOD` tool with a reachable fire (consumes nothing).
    Fire { item: u64 },
    /// Carried `HOTPLATE` tool with enough charges.
    Charges {
        item: u64,
        holder: u64,
        charges: u32,
    },
    /// Carried single-use `HEATPACK` (consumes 1 item).
    Consumed { item: u64 },
}

impl<'a> World<'a> {
    /// Whether this tool may heat the food of its owner.
    pub fn heats_food(&self, id: u64) -> bool {
        self.item_state(id).is_some_and(|state| state.heats_food)
    }

    /// Toggle `NativeItemState::heats_food` on a `HOTPLATE` or `HEATPACK` tool.
    /// Zero move cost, matching BN `iuse::toggle_heats_food`.
    pub(super) fn toggle_heats_food(&self, id: u64) -> Option<Result<Used<'a>, UseDenial>> {
        let item = self.instance(id)?;
        let mut next = self.clone();
        next.update_item_state(id, |state| {
            state.heats_food = !state.heats_food;
        })
        .ok()?;
        Some(Ok(Used {
            world: next,
            report: UseReport {
                before: item.kind,
                after: item.kind,
                moves: 0,
                care: None,
            },
        }))
    }

    /// Find an eligible carried food heater in BN `find_food_heater` priority order:
    /// 1. `HEAT_FOOD` when a fire is in reach (never needs toggle, consumes nothing).
    /// 2. `HOTPLATE` with enough charges (requires toggle when `require_toggle`).
    /// 3. `HEATPACK` (requires toggle when `require_toggle`).
    pub(in crate::world) fn find_food_heater(&self, require_toggle: bool) -> Option<Heater> {
        if !self.in_wave(gates::ITEMS_FOOD_HEATING) {
            return None;
        }
        let has_action = |kind: Item, action: &str| {
            self.uses_of(kind)
                .is_some_and(|uses| uses.values().any(|u| u.action == action))
        };
        let toggled =
            |id: u64| !require_toggle || self.item_state(id).is_some_and(|state| state.heats_food);
        let carried: Vec<_> = self
            .items
            .batches()
            .filter(|(_, batch)| batch.position.is_none())
            .collect();

        if self.nearby_fire() {
            if let Some(&(id, _)) = carried
                .iter()
                .find(|(_, b)| has_action(b.kind, "HEAT_FOOD"))
            {
                return Some(Heater::Fire { item: id });
            }
        }
        for &(id, batch) in &carried {
            if !has_action(batch.kind, "HOTPLATE") || !toggled(id) {
                continue;
            }
            let charges = self
                .item_definition(batch.kind)
                .map_or(1, |d| d.charges_per_use.max(1));
            if let Some((holder, level)) = self.power(id) {
                if level >= charges {
                    return Some(Heater::Charges {
                        item: id,
                        holder,
                        charges,
                    });
                }
            }
        }
        for &(id, batch) in &carried {
            if has_action(batch.kind, "HEATPACK") && toggled(id) {
                return Some(Heater::Consumed { item: id });
            }
        }
        None
    }

    /// Spend the resource required by `heater`.
    pub(in crate::world) fn consume_food_heater(&mut self, heater: Heater) {
        match heater {
            Heater::Fire { .. } => {}
            Heater::Charges {
                holder, charges, ..
            } => {
                self.drain(holder, charges);
            }
            Heater::Consumed { item } => {
                self.dismiss_item(item);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        character::NativeItemState, world::Action, Calendar, Catalog, MapSpec, Point, Survivor,
        Wave,
    };
    use serde_json::json;
    use std::sync::OnceLock;

    const HERE: Point = Point { x: 0, y: 0 };
    const NEXT: Point = Point { x: 1, y: 0 };

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::from_json(&json!([
                {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["FLAT","TRANSPARENT"]},
                {"type":"furniture","id":"f_freezer","name":"freezer","symbol":"z","move_cost_mod":0,"flags":["TRANSPARENT","FRIDGE","FREEZER"]},
                {"type":"AMMO","id":"battery","name":"battery","symbol":"=","color":"yellow","ammo_type":"battery","weight":"1 g","volume":"1 ml","stack_size":100,"count":10},
                {"type":"TOOL","id":"hotplate","name":"hotplate","symbol":";","color":"green","weight":"500 g","volume":"500 ml","ammo":["battery"],"initial_charges":10,"max_charges":10,"charges_per_use":2,"use_action":"HOTPLATE"},
                {"type":"GENERIC","id":"heatpack","name":"heat pack","symbol":";","color":"light_gray","weight":"200 g","volume":"100 ml","bashing":1,"cutting":1,"to_hit":1,"use_action":"HEATPACK"},
                {"type":"GENERIC","id":"clay_pot","name":"clay pot","symbol":")","color":"brown","weight":"500 g","volume":"1 L","use_action":"HEAT_FOOD"},
                {"type":"COMESTIBLE","id":"soup","name":"soup","comestible_type":"FOOD","calories":300,"weight":"200 g","volume":"250 ml","spoils_in":"10 days","flags":["EATEN_HOT"]},
                {"type":"COMESTIBLE","id":"broth","name":"broth","comestible_type":"DRINK","phase":"liquid","calories":100,"quench":10,"charges":1,"weight":"250 g","volume":"250 ml","spoils_in":"10 days","flags":["EATEN_HOT"]},
                {"type":"COMESTIBLE","id":"apple","name":"apple","comestible_type":"FOOD","calories":100,"weight":"150 g","volume":"250 ml","spoils_in":"10 days"},
                {"type":"morale_type","id":"morale_food_hot","text":"Ate a hot meal"},
                {"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,"autumn_temp":20,"winter_temp":20,
                 "base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,"weather_types":["clear"]},
                {"type":"weather_type","id":"clear","precip":"none"}
            ]).to_string()).unwrap()
        })
    }

    fn world(wave: Wave) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["..", "z."],
            "fill_ter": "t_floor",
            "furniture": { "z": "f_freezer" }
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
        w.enable_wave(wave).unwrap();
        let survivor = Survivor::new(data());
        w.set_survivor(survivor).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_training(&crate::character::CharacterProfile::valley(survivor, 0))
            .unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 1)
            .unwrap();
        w.enable_food_temperature().unwrap();
        w
    }

    fn carry(w: &mut World<'_>, id: &str) -> u64 {
        w.place_single_by_id(NEXT, id).unwrap();
        let item = w
            .instances()
            .filter(|i| i.position == Some(NEXT) && w.item_id(i.kind) == id)
            .map(|i| i.id)
            .max()
            .unwrap();
        assert!(matches!(
            w.apply(Action::Pickup(item)),
            crate::Outcome::PickedUp(_)
        ));
        item
    }

    fn toggle_use(w: &mut World<'_>, item: u64) {
        let row = w
            .item_uses()
            .into_iter()
            .find(|u| u.item == item && matches!(u.action.action.as_str(), "HOTPLATE" | "HEATPACK"))
            .expect("toggle action offered");
        let report = w.use_item(item, row.slot).unwrap();
        assert_eq!(report.moves, 0);
    }

    /// Toggling HOTPLATE or HEATPACK flips `heats_food` at zero move cost and
    /// omits the field from `NativeItemState` once toggled back off.
    #[test]
    fn hotplate_and_heatpack_toggle_and_omit_when_default() {
        let mut w = world(Wave::CURRENT);
        let plate = carry(&mut w, "hotplate");
        let pack = carry(&mut w, "heatpack");
        let before = w.elapsed_moves();
        assert!(w.item_state(plate).is_none());
        assert!(w.item_state(pack).is_none());

        toggle_use(&mut w, plate);
        toggle_use(&mut w, pack);
        assert!(w.item_state(plate).unwrap().heats_food);
        assert!(w.item_state(pack).unwrap().heats_food);
        assert_eq!(w.elapsed_moves(), before);

        toggle_use(&mut w, plate);
        toggle_use(&mut w, pack);
        assert!(w.item_state(plate).is_none());
        assert!(w.item_state(pack).is_none());
    }

    /// Eating `EATEN_HOT` food grants `morale_food_hot` only when a toggled
    /// heater warms it; other food never spends a heater charge.
    #[test]
    fn eaten_hot_morale_bonus_with_a_toggled_heater_only() {
        let mut cold_world = world(Wave::CURRENT);
        let soup = carry(&mut cold_world, "soup");
        let _plate = carry(&mut cold_world, "hotplate"); // untoggled
        assert!(cold_world.consume_food(soup, true).is_ok());
        assert_eq!(cold_world.training().unwrap().effective_morale(), 0);

        let mut hot_world = world(Wave::CURRENT);
        let soup = carry(&mut hot_world, "soup");
        let plate = carry(&mut hot_world, "hotplate");
        toggle_use(&mut hot_world, plate);
        let apple = carry(&mut hot_world, "apple");
        assert!(hot_world.consume_food(apple, true).is_ok());
        assert_eq!(hot_world.tool_charges(plate), Some(10));

        assert!(hot_world.consume_food(soup, true).is_ok());
        assert_eq!(hot_world.tool_charges(plate), Some(8));
        assert!(hot_world.training().unwrap().effective_morale() > 0);
    }

    /// Before `gates::ITEMS_FOOD_HEATING`, no toggle is listed and `update_item_state` rejects heating fields.
    #[test]
    fn heated_food_gate_keeps_released_waves_unchanged() {
        let mut w = world(Wave::try_from(2).unwrap());
        let plate = carry(&mut w, "hotplate");
        assert!(w.item_uses().iter().all(|u| u.item != plate));
        assert!(w
            .update_item_state(plate, |s| {
                *s = NativeItemState {
                    heats_food: true,
                    ..Default::default()
                };
            })
            .is_err());
    }

    /// Consuming a wielded `HEATPACK` clears `weapon_instance()` so no dangling
    /// equipment reference remains, and the resulting world restores cleanly.
    #[test]
    fn wielded_heatpack_unequips_and_restores_cleanly() {
        let mut w = world(Wave::CURRENT);
        let soup = carry(&mut w, "soup");
        let pack = carry(&mut w, "heatpack");
        toggle_use(&mut w, pack);
        let out = w.apply(Action::ToggleInstance(pack));
        assert_eq!(w.weapon_instance(), Some(pack), "{out:?}");

        w.consume_food(soup, true).unwrap();
        assert!(w.instance(pack).is_none());
        assert!(w.weapon_instance().is_none());

        let snap = w.snapshot().unwrap();
        let mut restored = world(Wave::CURRENT);
        restored
            .restore_snapshot(&snap, |_| anyhow::bail!("no other zone"))
            .unwrap();
        assert!(restored.weapon_instance().is_none());
    }
}
