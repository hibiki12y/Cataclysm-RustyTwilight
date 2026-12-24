//! Food heating and thawing with `HOTPLATE`, `HEAT_FOOD`, and `HEATPACK`.
//!
//! Matches BN `src/iuse.cpp:toggle_heats_food`, `src/item_factory.cpp` legacy
//! heating conversion, and `src/consumption.cpp:find_food_heater`.
//!
//! - `HOTPLATE` and `HEATPACK` toggle the per-item `heats_food` flag (0 moves).
//! - `HEAT_FOOD` needs no toggle; it works whenever a fire is in reach and
//!   consumes nothing.
//! - Heating a specific food item with [`World::heat_food`] works with any
//!   available heat source (fire > charged hotplate > heat pack), thaws frozen
//!   food at a higher move cost, records per-item temperature and cooling time
//!   in `NativeItemState::heated`, and cools according to ambient temperature.

use anyhow::{ensure, Context, Result};

use super::{
    super::{
        super::gates,
        temperature::{cooling_seconds, HEATED_TEMP_C},
        Item, World,
    },
    UseDenial, UseReport, Used,
};
use crate::{character::HeatedFood, MOVES_PER_TURN};

/// Moves to heat non-frozen food (1 turn).
pub const HEAT_MOVES: u32 = MOVES_PER_TURN;
/// Moves to thaw and heat frozen food (6 turns).
pub const THAW_MOVES: u32 = MOVES_PER_TURN * 6;

/// Heat source selected for warming food, in BN `find_food_heater` priority order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Heater {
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

/// Summary of heating a specific food item with [`World::heat_food`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HeatReport {
    pub item: u64,
    pub heater: Heater,
    pub thawed: bool,
    pub moves: u32,
    pub temp_c: i16,
    pub cools_at: u64,
}

impl<'a> World<'a> {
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

    /// Heat (and thaw, if frozen) a specific accessible food item using any
    /// available carried heat source. Refuses without spending materials or
    /// time if no heat source is available or the item is not food.
    pub fn heat_food(&mut self, food_id: u64) -> Result<HeatReport> {
        ensure!(
            self.in_wave(gates::ITEMS_FOOD_HEATING),
            "food heating is not enabled"
        );
        ensure!(self.hp > 0, "only the living heat food");
        ensure!(
            !self.boarded_vehicle().is_some_and(|v| v.speed != 0),
            "stop the vehicle first"
        );
        let item = self.instance(food_id).context("no such item")?;
        if let Some(pos) = item.position {
            ensure!(self.can_access_items(pos), "food is out of reach");
        }
        ensure!(self.food(food_id).is_some(), "item is not food");
        let heater = self
            .find_food_heater(false)
            .context("no heat source available")?;

        let ambient = self.room_or_ambient_c(item.position);
        let in_freezer = item.position.is_some_and(|pos| {
            self.map
                .at(pos)
                .and_then(|c| c.furniture)
                .is_some_and(|f| f.flags.contains("FREEZER"))
        });
        let thawed = (ambient < 0.0 || in_freezer) && !self.is_heated_thawed(food_id);
        let moves = if thawed { THAW_MOVES } else { HEAT_MOVES };
        let cost = self.elapsed_cost(moves);
        let finish_secs = (self.elapsed_moves + u64::from(cost)) / u64::from(MOVES_PER_TURN);
        let cools_at = finish_secs + cooling_seconds(ambient);

        let mut next = self.clone();
        next.consume_food_heater(heater);
        next.update_item_state(food_id, |state| {
            state.heated = Some(HeatedFood {
                temp_c: HEATED_TEMP_C,
                cools_at,
            });
        })?;
        next.work(cost)?;
        *self = next;
        Ok(HeatReport {
            item: food_id,
            heater,
            thawed,
            moves,
            temp_c: HEATED_TEMP_C,
            cools_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        character::NativeItemState,
        world::{items::FoodStorage, Action},
        Calendar, Catalog, FieldKind, MapSpec, Point, Survivor, Wave,
    };
    use serde_json::json;
    use std::sync::OnceLock;

    const HERE: Point = Point { x: 0, y: 0 };
    const NEXT: Point = Point { x: 1, y: 0 };
    const FREEZER: Point = Point { x: 0, y: 1 };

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

    /// Ambient temperature scales how long heated food stays warm: colder air
    /// cools food much faster than warm air.
    #[test]
    fn cooling_seconds_follows_ambient_temperature() {
        assert_eq!(cooling_seconds(-20.0), 300);
        assert_eq!(cooling_seconds(0.0), 1400);
        assert_eq!(cooling_seconds(20.0), 2500);
        assert_eq!(cooling_seconds(40.0), 3600);
        assert!(cooling_seconds(-10.0) < cooling_seconds(20.0));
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

    /// `heat_food` refuses without spending time or resources when no heat
    /// source is available, and otherwise picks fire > hotplate > heatpack.
    #[test]
    fn heat_food_uses_fire_then_hotplate_then_heatpack_and_refuses_without_source() {
        let mut w = world(Wave::CURRENT);
        let soup = carry(&mut w, "soup");
        let before_moves = w.elapsed_moves();
        assert!(w.heat_food(soup).is_err());
        assert_eq!(w.elapsed_moves(), before_moves);
        assert!(w.item_state(soup).is_none());

        let pack = carry(&mut w, "heatpack");
        let plate = carry(&mut w, "hotplate");
        let pot = carry(&mut w, "clay_pot");
        w.add_field(NEXT, FieldKind::Fire, 1).unwrap();

        let report = w.heat_food(soup).unwrap();
        assert_eq!(report.heater, Heater::Fire { item: pot });
        assert_eq!(w.tool_charges(plate), Some(10));
        assert!(w.instance(pack).is_some());

        // Without fire, hotplate takes priority over heatpack.
        let mut w2 = world(Wave::CURRENT);
        let soup2 = carry(&mut w2, "soup");
        let pack2 = carry(&mut w2, "heatpack");
        let plate2 = carry(&mut w2, "hotplate");
        let _pot2 = carry(&mut w2, "clay_pot");
        let report = w2.heat_food(soup2).unwrap();
        assert!(
            matches!(report.heater, Heater::Charges { item, charges: 2, .. } if item == plate2)
        );
        assert_eq!(w2.tool_charges(plate2), Some(8));
        assert!(w2.instance(pack2).is_some());

        for _ in 0..4 {
            w2.heat_food(soup2).unwrap();
        }
        assert_eq!(w2.tool_charges(plate2), Some(0));

        let report = w2.heat_food(soup2).unwrap();
        assert_eq!(report.heater, Heater::Consumed { item: pack2 });
        assert!(w2.instance(pack2).is_none());
    }

    /// Heating food in a freezer thaws it at `THAW_MOVES`, marks its
    /// temperature as `FoodStorage::Heater`, and lets it cool back to freezer
    /// temperature once `cools_at` has passed.
    #[test]
    fn heating_frozen_food_costs_thaw_moves_and_cools_over_time() {
        let mut w = world(Wave::CURRENT);
        let _plate = carry(&mut w, "hotplate");
        w.place_single_by_id(FREEZER, "soup").unwrap();
        let soup = w
            .instances()
            .find(|i| i.position == Some(FREEZER))
            .unwrap()
            .id;

        let start = w.elapsed_moves();
        let report = w.heat_food(soup).unwrap();
        assert!(report.thawed);
        assert_eq!(report.moves, THAW_MOVES);
        assert!(w.elapsed_moves() > start);

        let warm = w.food(soup).unwrap().temperature.unwrap();
        assert_eq!(warm.storage, FoodStorage::Heater);
        assert!(warm.temperature_c >= super::super::super::temperature::WARM_THRESHOLD_C);

        let wait_moves = ((report.cools_at + 1) * u64::from(MOVES_PER_TURN))
            .saturating_sub(w.elapsed_moves()) as u32;
        w.work(wait_moves).unwrap();
        let cold = w.food(soup).unwrap().temperature.unwrap();
        assert_eq!(cold.storage, FoodStorage::Freezer);
    }

    /// Eating `EATEN_HOT` food grants `morale_food_hot` only when warmed by a
    /// heater or already hot; non-`EATEN_HOT` food never spends a heater.
    #[test]
    fn eaten_hot_morale_bonus_with_heater_or_warm_food_only() {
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

        // Already-heated food grants morale without spending another heater charge.
        let mut pre_world = world(Wave::CURRENT);
        let soup = carry(&mut pre_world, "soup");
        let plate = carry(&mut pre_world, "hotplate");
        pre_world.heat_food(soup).unwrap();
        assert_eq!(pre_world.tool_charges(plate), Some(8));
        assert!(pre_world.consume_food(soup, true).is_ok());
        assert_eq!(pre_world.tool_charges(plate), Some(8));
        assert!(pre_world.training().unwrap().effective_morale() > 0);
    }

    /// Before `gates::ITEMS_FOOD_HEATING`, no toggle is listed, `heat_food`
    /// refuses without cost, and `update_item_state` rejects heating fields.
    #[test]
    fn heated_food_gate_keeps_released_waves_unchanged() {
        let mut w = world(Wave::try_from(2).unwrap());
        let plate = carry(&mut w, "hotplate");
        let soup = carry(&mut w, "soup");
        let before = w.elapsed_moves();
        assert!(w.item_uses().iter().all(|u| u.item != plate));
        assert!(w.heat_food(soup).is_err());
        assert_eq!(w.elapsed_moves(), before);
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
        let out = w.apply(Action::ToggleInstance(pack));
        assert_eq!(w.weapon_instance(), Some(pack), "{out:?}");

        let report = w.heat_food(soup).unwrap();
        assert_eq!(report.heater, Heater::Consumed { item: pack });
        assert!(w.instance(pack).is_none());
        assert!(w.weapon_instance().is_none());

        let snap = w.snapshot().unwrap();
        let mut restored = world(Wave::CURRENT);
        restored
            .restore_snapshot(&snap, |_| anyhow::bail!("no other zone"))
            .unwrap();
        assert!(restored.weapon_instance().is_none());
        assert!(restored.item_state(soup).and_then(|s| s.heated).is_some());
    }

    /// When `update_item_state` rejects a loose liquid, `heat_food` leaves
    /// heater charges, heatpacks, and `elapsed_moves` completely untouched.
    #[test]
    fn heat_food_failure_on_loose_liquid_spends_nothing() {
        let mut w = world(Wave::CURRENT);
        let plate = carry(&mut w, "hotplate");
        let pack = carry(&mut w, "heatpack");
        let broth_kind = w.map.catalog().item_kind("broth").unwrap();
        let broth = *w
            .place_loose_liquid(NEXT, broth_kind, 1, None)
            .unwrap()
            .start();
        let before_moves = w.elapsed_moves();

        assert!(w.heat_food(broth).is_err());
        assert_eq!(w.tool_charges(plate), Some(10));
        assert!(w.instance(pack).is_some());
        assert_eq!(w.elapsed_moves(), before_moves);
    }

    /// A toggled `heats_food: true` tool and a `HeatedFood` item round-trip
    /// through `WorldSnapshot`, while an earlier-wave world rejects both.
    #[test]
    fn heated_state_round_trips_and_earlier_wave_rejects_snapshot() {
        let mut w = world(Wave::CURRENT);
        let plate = carry(&mut w, "hotplate");
        let soup = carry(&mut w, "soup");
        toggle_use(&mut w, plate);
        let report = w.heat_food(soup).unwrap();

        let snap = w.snapshot().unwrap();
        let mut restored = world(Wave::CURRENT);
        restored
            .restore_snapshot(&snap, |_| anyhow::bail!("no other zone"))
            .unwrap();
        assert!(restored.item_state(plate).unwrap().heats_food);
        assert_eq!(
            restored.item_state(soup).unwrap().heated,
            Some(HeatedFood {
                temp_c: HEATED_TEMP_C,
                cools_at: report.cools_at,
            })
        );

        let mut old = world(Wave::of_release("0.209.0").unwrap());
        assert!(old
            .restore_snapshot(&snap, |_| anyhow::bail!("no other zone"))
            .is_err());
    }
}
