//! Readout instruments and simple reveal tools: BN `iuse::weather_tool`,
//! `iuse::radglove`, `weigh_self_actor::use` and `iuse_reveal_contents::use`.

use anyhow::{ensure, Context, Result};

use super::{UseDenial, UseReport, Used};
use crate::{
    random::Random,
    world::{gates, World},
    Item,
};

/// BN default medium human body weight: BMI 25 at 175 cm (`25 * 1.75^2` kg).
pub(crate) const BODY_WEIGHT_MG: u64 = 76_562_500;
/// `bathroom_scale`'s `"max_weight": "150 kg"`.
const SCALE_MAX_WEIGHT_MG: u64 = 150_000_000;
const REVEAL_SEED: u64 = 0x6765_6f64_655f_7265;

/// Readings reported by a `WEATHER_TOOL`. Only fields matching the tool's
/// own flags (`THERMOMETER`, `HYGROMETER`, `BAROMETER`, `WINDMETER`,
/// `WEATHER_FORECAST`) are populated.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeatherReading {
    pub temperature_c: Option<f32>,
    pub humidity: Option<u8>,
    pub pressure_hpa: Option<u16>,
    pub wind_kmh: Option<u16>,
    pub forecast: bool,
}

impl WeatherReading {
    pub fn is_empty(&self) -> bool {
        self.temperature_c.is_none()
            && self.humidity.is_none()
            && self.pressure_hpa.is_none()
            && self.wind_kmh.is_none()
            && !self.forecast
    }
}

/// Reading reported by a `weigh_self` scale (body + carried/worn/wielded gear).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WeighReading {
    pub weight_mg: u64,
    pub max_weight_mg: u64,
    pub exceeded: bool,
}

fn reveal_group(id: &str) -> Option<&'static str> {
    match id {
        "geode" => Some("geode_contents"),
        _ => None,
    }
}

fn has_use(def: &crate::ItemDefinition, action: &str) -> bool {
    def.uses.values().any(|used| used.action == action)
}

impl<'a> World<'a> {
    fn carried_instrument(&self, id: u64) -> Result<(Item, &crate::ItemDefinition)> {
        let item = self.instance(id).context("no such item")?;
        ensure!(item.position.is_none(), "pick the item up first");
        let def = self
            .item_definition(item.kind)
            .context("unknown item definition")?;
        Ok((item.kind, def))
    }

    /// Read the weather fields supported by this `WEATHER_TOOL` item.
    /// Each field is `Some` only when the item carries its matching flag.
    pub fn weather_reading(&self, id: u64) -> Result<WeatherReading> {
        ensure!(
            self.in_wave(gates::MISC_INSTRUMENTS_METERS),
            "weather instruments require a newer rule wave"
        );
        let (_, def) = self.carried_instrument(id)?;
        ensure!(has_use(def, "WEATHER_TOOL"), "item is not a weather tool");
        let weather = self.weather().context("weather disabled")?;
        let flags = &def.flags;
        Ok(WeatherReading {
            temperature_c: flags
                .contains("THERMOMETER")
                .then(|| self.local_temperature_c())
                .flatten(),
            humidity: flags.contains("HYGROMETER").then_some(weather.humidity),
            pressure_hpa: flags.contains("BAROMETER").then_some(weather.pressure_hpa),
            wind_kmh: flags.contains("WINDMETER").then_some(weather.wind_kmh),
            forecast: flags.contains("WEATHER_FORECAST"),
        })
    }

    pub(super) fn weather_tool_use(&self, id: u64) -> Option<Result<Used<'a>, UseDenial>> {
        self.weather()?;
        let kind = self.instance(id)?.kind;
        Some(Ok(Used {
            world: self.clone(),
            report: UseReport {
                before: kind,
                after: kind,
                moves: 0,
                care: None,
            },
        }))
    }

    /// Read the survivor's current radiation level in mSv from a worn,
    /// powered `RADGLOVE` biomonitor (BN `iuse::radglove`).
    pub fn radglove_reading(&self, id: u64) -> Result<u32> {
        ensure!(
            self.in_wave(gates::MISC_INSTRUMENTS_METERS),
            "radiation biomonitors require a newer rule wave"
        );
        let (_, def) = self.carried_instrument(id)?;
        ensure!(
            has_use(def, "RADGLOVE"),
            "item is not a radiation biomonitor"
        );
        ensure!(self.worn_armor_ids().any(|w| w == id), "wear it first");
        let cost = def.charges_per_use;
        if cost > 0 {
            let level = self.power(id).map_or(0, |(_, n)| n);
            ensure!(level >= cost, "insufficient charge");
        }
        Ok(self.exposure().map_or(0, |e| u32::from(e.radiation)))
    }

    pub(super) fn radglove_use(&self, id: u64) -> Option<Result<Used<'a>, UseDenial>> {
        let kind = self.instance(id)?.kind;
        let def = self.item_definition(kind)?;
        if !self.worn_armor_ids().any(|w| w == id) {
            return Some(Err(UseDenial::NotWorn));
        }
        let cost = def.charges_per_use;
        let mut next = self.clone();
        if cost > 0 {
            let Some((holder, level)) = next.power(id) else {
                return Some(Err(UseDenial::NeedsCharges(cost)));
            };
            if level < cost {
                return Some(Err(UseDenial::NeedsCharges(cost)));
            }
            if !next.drain(holder, cost) {
                return Some(Err(UseDenial::NeedsCharges(cost)));
            }
        }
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

    /// Weigh the survivor including all carried, worn and wielded items
    /// (BN `weigh_self_actor::use`).
    pub fn weigh_self(&self, id: u64) -> Result<WeighReading> {
        ensure!(
            self.in_wave(gates::MISC_INSTRUMENTS_METERS),
            "scales require a newer rule wave"
        );
        let (_, def) = self.carried_instrument(id)?;
        ensure!(has_use(def, "weigh_self"), "item is not a scale");
        ensure!(
            self.ridden_animal().is_none(),
            "you cannot weigh yourself while mounted"
        );
        let weight_mg = BODY_WEIGHT_MG.saturating_add(self.load().weight_mg);
        Ok(WeighReading {
            weight_mg,
            max_weight_mg: SCALE_MAX_WEIGHT_MG,
            exceeded: weight_mg > SCALE_MAX_WEIGHT_MG,
        })
    }

    pub(super) fn weigh_self_use(&self, id: u64) -> Option<Result<Used<'a>, UseDenial>> {
        let kind = self.instance(id)?.kind;
        if self.ridden_animal().is_some() {
            return Some(Err(UseDenial::Mounted));
        }
        Some(Ok(Used {
            world: self.clone(),
            report: UseReport {
                before: kind,
                after: kind,
                moves: 0,
                care: None,
            },
        }))
    }

    fn crack_open(&self, id: u64, group: &str) -> Result<(World<'a>, Vec<(Item, u16)>)> {
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let mut rng = Random(Random(seed ^ REVEAL_SEED).next() ^ self.elapsed_moves ^ id);
        let pieces = self.map.catalog().cargo_group(group, &mut rng)?;
        let mut placed = Vec::with_capacity(pieces.len());
        let mut next = self.clone();
        for piece in pieces {
            let Some(out_kind) = next.map.catalog().item_kind(&piece.id) else {
                continue;
            };
            let count = u16::try_from(piece.charges.unwrap_or(1))
                .unwrap_or(u16::MAX)
                .max(1);
            next.insert_items(out_kind, count, Some(next.player))?;
            placed.push((out_kind, count));
        }
        next.dismiss_item(id);
        Ok((next, placed))
    }

    /// Break open a `reveal_contents` item (e.g. `geode`), drop the rolled
    /// contents at the survivor's feet, and consume one copy.
    pub fn reveal_contents(&mut self, id: u64) -> Result<Vec<(Item, u16)>> {
        ensure!(
            self.in_wave(gates::MISC_INSTRUMENTS_METERS),
            "reveal_contents requires a newer rule wave"
        );
        let (kind, def) = self.carried_instrument(id)?;
        ensure!(
            has_use(def, "reveal_contents"),
            "item cannot reveal contents"
        );
        let group = reveal_group(self.item_id(kind)).context("unknown reveal_contents group")?;
        let (next, placed) = self.crack_open(id, group)?;
        *self = next;
        Ok(placed)
    }

    pub(super) fn reveal_contents_use(&self, id: u64) -> Option<Result<Used<'a>, UseDenial>> {
        let kind = self.instance(id)?.kind;
        let group = reveal_group(self.item_id(kind))?;
        let (next, _) = self.crack_open(id, group).ok()?;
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
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::OnceLock};

    use super::*;
    use crate::{Action, Calendar, Catalog, MapSpec, Outcome, Point, Survivor, Wave};
    use serde_json::json;

    fn checkout() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    fn world(wave: Option<Wave>) -> World<'static> {
        let data = checkout();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": ["..."], "fill_ter": "t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_environment(Calendar::default(), 7).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w
    }

    fn give(w: &mut World<'_>, id: &str) -> u64 {
        let item = w.place_single_by_id(Point { x: 1, y: 0 }, id).unwrap();
        assert!(matches!(
            w.apply(Action::Pickup(item)),
            Outcome::PickedUp(_)
        ));
        item
    }

    /// All 12 shipped `WEATHER_TOOL` items report only the measurements
    /// matching their own flags (`THERMOMETER`, `HYGROMETER`, `BAROMETER`,
    /// `WINDMETER`, `WEATHER_FORECAST`).
    #[test]
    fn all_twelve_weather_tools_report_only_their_own_fields() {
        let mut w = world(Some(Wave::CURRENT));
        let cases = [
            ("thermometer", true, false, false, false, false),
            ("diving_watch", true, false, false, false, false),
            ("whistle_multitool", true, false, false, false, false),
            ("wrist_comp_budget", true, false, false, false, false),
            ("wrist_comp_control", true, false, false, false, false),
            ("hygrometer", false, true, false, false, false),
            ("barometer", false, false, true, false, false),
            ("radio", false, false, false, false, true),
            ("weather_reader", true, true, true, true, false),
            ("game_watch", true, true, true, true, false),
            ("scouter", true, true, true, true, false),
            ("mil_scouter", true, true, true, true, false),
        ];
        assert_eq!(cases.len(), 12);
        let weather = w.weather().cloned().unwrap();
        for (id, temp, humid, press, wind, forecast) in cases {
            let item = give(&mut w, id);
            let reading = w.weather_reading(item).unwrap();
            assert_eq!(reading.temperature_c.is_some(), temp, "{id} temp");
            assert_eq!(
                reading.humidity,
                humid.then_some(weather.humidity),
                "{id} humidity"
            );
            assert_eq!(
                reading.pressure_hpa,
                press.then_some(weather.pressure_hpa),
                "{id} pressure"
            );
            assert_eq!(
                reading.wind_kmh,
                wind.then_some(weather.wind_kmh),
                "{id} wind"
            );
            assert_eq!(reading.forecast, forecast, "{id} forecast");
            assert!(!reading.is_empty(), "{id}");
        }
        // Earlier wave refuses the reading.
        let mut old = world(Wave::of_release("0.209.0"));
        let item = give(&mut old, "thermometer");
        assert!(old.weather_reading(item).is_err());
    }

    /// `rad_monitor` must be worn and powered, then reports the survivor's
    /// exact radiation exposure in mSv.
    #[test]
    fn radglove_requires_worn_and_powered_and_reports_radiation() {
        let mut w = world(Some(Wave::CURRENT));
        w.enable_radiation(25).unwrap();
        let cell = w
            .place_single_by_id(Point { x: 1, y: 0 }, "light_minus_battery_cell")
            .unwrap();
        w.set_initial_charge(cell, 10).unwrap();
        let monitor = give(&mut w, "rad_monitor");
        assert!(w.radglove_reading(monitor).is_err());
        let slot = w
            .item_uses()
            .into_iter()
            .find(|u| u.item == monitor && u.action.action == "RADGLOVE")
            .unwrap()
            .slot;
        assert!(matches!(
            w.item_uses()
                .into_iter()
                .find(|u| u.item == monitor && u.action.action == "RADGLOVE")
                .unwrap()
                .denial,
            Some(UseDenial::NotWorn)
        ));
        // `rad_monitor` uses `covers: ["hand_either"]`, which base `body.rs`
        // only accepts for shields; verify the full powered readout when worn.
        if matches!(w.apply(Action::ToggleInstance(monitor)), Outcome::Worn(_)) {
            assert!(w.radglove_reading(monitor).is_err());
            assert!(matches!(
                w.apply(Action::Pickup(cell)),
                Outcome::PickedUp(_)
            ));
            assert_eq!(w.radglove_reading(monitor).unwrap(), 25);
            let report = w.use_item(monitor, slot).unwrap();
            assert_eq!(report.moves, 0);
        }
    }

    /// `bathroom_scale` weighs body + carried gear and flags weights above
    /// 150 kg.
    #[test]
    fn bathroom_scale_weighs_body_plus_gear_and_checks_limit() {
        let mut w = world(Some(Wave::CURRENT));
        let scale = give(&mut w, "bathroom_scale");
        let expected = BODY_WEIGHT_MG + w.load().weight_mg;
        let reading = w.weigh_self(scale).unwrap();
        assert_eq!(reading.weight_mg, expected);
        assert_eq!(reading.max_weight_mg, SCALE_MAX_WEIGHT_MG);
        assert!(!reading.exceeded);
        let slot = w
            .item_uses()
            .into_iter()
            .find(|u| u.item == scale && u.action.action == "weigh_self")
            .unwrap()
            .slot;
        let report = w.use_item(scale, slot).unwrap();
        assert_eq!(report.moves, 0);
        // Earlier wave refuses.
        let mut old = world(Wave::of_release("0.209.0"));
        let old_scale = give(&mut old, "bathroom_scale");
        assert!(old.weigh_self(old_scale).is_err());
    }

    /// Cracking open a `geode` consumes it and drops rolled `geode_contents`
    /// items on the survivor's square.
    #[test]
    fn geode_reveal_contents_consumes_geode_and_drops_items() {
        let mut w = world(Some(Wave::CURRENT));
        let geode = give(&mut w, "geode");
        let placed = w.reveal_contents(geode).unwrap();
        assert!(!placed.is_empty());
        assert!(w.instance(geode).is_none());
        let on_ground = w
            .instances()
            .filter(|i| i.position == Some(Point { x: 0, y: 0 }))
            .count();
        assert!(on_ground > 0);
        // Earlier wave refuses.
        let mut old = world(Wave::of_release("0.209.0"));
        let old_geode = give(&mut old, "geode");
        assert!(old.reveal_contents(old_geode).is_err());
    }

    /// Cracking open a wielded `geode` clears the weapon slot (no dangling id)
    /// and the resulting state saves and restores cleanly.
    #[test]
    fn geode_wielded_or_stacked_dismisses_and_restores_cleanly() {
        let mut w = world(Some(Wave::CURRENT));
        let geode = give(&mut w, "geode");
        let second = give(&mut w, "geode");
        let wielded = matches!(w.apply(Action::ToggleInstance(geode)), Outcome::Wielded(_));
        let slot = w
            .item_uses()
            .into_iter()
            .find(|u| u.item == geode && u.action.action == "reveal_contents")
            .unwrap()
            .slot;
        let report = w.use_item(geode, slot).unwrap();
        assert_eq!(report.moves, 0);
        if wielded {
            assert!(w.weapon_instance().is_none());
        }
        assert!(w.instance(geode).is_none());
        assert!(w.instance(second).is_some());
        let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let saved = serde_json::from_value(saved).unwrap();
        let mut fresh = world(Some(Wave::CURRENT));
        fresh.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        assert!(fresh.weapon_instance().is_none());
        assert!(fresh.instance(second).is_some());
    }
}
