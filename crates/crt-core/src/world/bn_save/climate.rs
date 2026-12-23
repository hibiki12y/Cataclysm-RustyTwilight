//! The temperature, wetness and frostbite of each body part of a BN survivor.
//!
//! BN keeps them in `player.body.<part>` (`src/game/bodypart.cpp`), and older
//! saves in three arrays of the twelve body parts that replace them
//! (`Character::load` in `src/savegame_json.cpp`). A temperature is 27 °C plus
//! 0.002 °C for each unit. The wetness counts up to the drench capacity of the
//! part (`data/json/body_parts.json`). BN's `temp_conv` is not kept, because
//! CRT computes its target temperature again each minute.

use super::BODY;
use crate::world::{BodyTemperature, ThermalPart};
use anyhow::{ensure, Context, Result};
use serde_json::Value;

/// The names and drench capacities of BN, in the order of [`ThermalPart::ALL`].
const PARTS: [(&str, i64); 11] = [
    ("torso", 40),
    ("head", 7),
    ("arm_l", 10),
    ("arm_r", 10),
    ("leg_l", 11),
    ("leg_r", 11),
    ("mouth", 1),
    ("hand_l", 3),
    ("hand_r", 3),
    ("foot_l", 3),
    ("foot_r", 3),
];
/// The legacy arrays follow the body part enum of BN, without `num_bp`.
const LEGACY_PARTS: usize = BODY.len() - 1;
/// BN's normal temperature of 37 °C in its own units.
const NORMAL: i64 = 5000;
const CENTI_C: std::ops::RangeInclusive<i64> = 1500..=5500;
const FROSTBITE: std::ops::RangeInclusive<i64> = 0..=4200;

pub(super) type Parts = [BodyTemperature; 11];

pub(super) struct Climate {
    pub parts: Parts,
    /// A temperature was outside the range that CRT plays.
    pub limited: bool,
}

/// Read the parts of `player`. A save that has only the normal values, or none
/// at all, gives nothing: the survivor then starts as every CRT survivor does.
pub(super) fn read(player: &Value) -> Result<Option<Climate>> {
    let legacy = legacy(player)?;
    let recovering = recovering(player);
    let mut limited = false;
    let mut parts = ThermalPart::ALL.map(BodyTemperature::new);
    for (index, (out, (id, capacity))) in parts.iter_mut().zip(PARTS).enumerate() {
        let body = &player["body"][id];
        let number = |key: &str| -> Result<Option<i64>> {
            match &body[key] {
                Value::Null => Ok(None),
                value => value
                    .as_i64()
                    .map(Some)
                    .with_context(|| format!("invalid BN {id} {key}")),
            }
        };
        let (mut temperature, mut timer) = (number("temp_cur")?, number("frostbite_timer")?);
        if let Some(arrays) = &legacy {
            let at = BODY.iter().position(|name| *name == id).expect("BN part");
            temperature = Some(arrays[0][at]);
            timer = Some(arrays[1][at]);
        }
        let centi_c = centi_c(temperature.unwrap_or(NORMAL));
        limited |= !CENTI_C.contains(&centi_c);
        out.centi_c = centi_c.clamp(*CENTI_C.start(), *CENTI_C.end()) as i16;
        let wetness = number("wetness")?.unwrap_or(0).clamp(0, capacity);
        out.wetness = (100 * wetness / capacity) as u8;
        // BN only advances the timers of the mouth, the hands and the feet.
        if out.part.extremity() {
            let timer = timer.unwrap_or(0);
            out.frostbite_timer = timer.clamp(*FROSTBITE.start(), *FROSTBITE.end()) as u16;
            out.recovering = recovering[index] && (1..3600).contains(&out.frostbite_timer);
        }
    }
    Ok((parts != ThermalPart::ALL.map(BodyTemperature::new))
        .then_some(Climate { parts, limited }))
}

/// Round away from 37 °C, so that a value just past one of BN's thresholds
/// stays past it.
fn centi_c(units: i64) -> i64 {
    let units = units.clamp(-1_000_000, 1_000_000);
    let below = 2700 + units.div_euclid(5);
    if units > NORMAL && units.rem_euclid(5) != 0 {
        below + 1
    } else {
        below
    }
}

/// `temp_cur` and `frostbite_timer` of a save from before the body parts kept
/// them. BN reads them only when `temp_conv` is there too.
fn legacy(player: &Value) -> Result<Option<[Vec<i64>; 2]>> {
    let [Some(current), Some(_), Some(frost)] =
        ["temp_cur", "temp_conv", "frostbite_timer"].map(|key| player.get(key))
    else {
        return Ok(None);
    };
    let read = |value: &Value| -> Result<Vec<i64>> {
        let row: Vec<i64> =
            serde_json::from_value(value.clone()).context("invalid BN body temperature")?;
        ensure!(row.len() == LEGACY_PARTS, "invalid BN body temperature");
        Ok(row)
    };
    Ok(Some([read(current)?, read(frost)?]))
}

/// The parts that have the effect `frostbite_recovery`, in the order of
/// [`PARTS`]. The effect reader of the import checks the rows themselves.
fn recovering(player: &Value) -> [bool; 11] {
    let mut found = [false; 11];
    let rows = player["effects"]["frostbite_recovery"].as_object();
    for key in rows.into_iter().flat_map(|rows| rows.keys()) {
        let name = key.parse::<usize>().ok().and_then(|at| BODY.get(at));
        if let Some(at) = PARTS.iter().position(|(id, _)| Some(id) == name) {
            found[at] = true;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parts(player: Value) -> Parts {
        read(&player).unwrap().expect("climate").parts
    }

    /// The order is that of CRT, so each row must name its own part.
    #[test]
    fn the_rows_follow_the_parts_of_crt() {
        for (part, (id, _)) in ThermalPart::ALL.iter().zip(PARTS) {
            assert_eq!(serde_json::to_value(part).unwrap(), id);
        }
    }

    /// Checks the unit of BN: 5000 is 37 °C, 3500 is 34 °C and 500 is 28 °C. A
    /// value one unit past a threshold must not round back onto it.
    #[test]
    fn a_temperature_keeps_its_side_of_a_threshold() {
        for (units, expected) in [
            (5000, 3700),
            (3500, 3400),
            (3499, 3399),
            (500, 2800),
            (6500, 4000),
            (6501, 4001),
            (-1, 2699),
        ] {
            assert_eq!(centi_c(units), expected, "{units}");
        }
    }

    /// BN writes values far outside what CRT plays, and negative timers in
    /// older saves. They load with the nearest value that CRT accepts.
    #[test]
    fn values_outside_the_ranges_are_limited() {
        let climate = read(&json!({"body": {
            "torso": {"temp_cur": 40000, "frostbite_timer": 900, "wetness": -3},
            "hand_l": {"temp_cur": -20000, "frostbite_timer": -5, "wetness": 99},
            "foot_r": {"frostbite_timer": 9000},
        }}))
        .unwrap()
        .unwrap();
        assert!(climate.limited);
        let [torso, .., hand_l, _, _, foot_r] = climate.parts;
        assert_eq!(
            (torso.centi_c, torso.frostbite_timer, torso.wetness),
            (5500, 0, 0)
        );
        assert_eq!(
            (hand_l.centi_c, hand_l.frostbite_timer, hand_l.wetness),
            (1500, 0, 100)
        );
        assert_eq!(foot_r.frostbite_timer, 4200);
    }

    /// The legacy arrays replace the temperature and the timer of the body
    /// records, in BN's order of parts, and leave the wetness alone.
    #[test]
    fn legacy_arrays_replace_the_body_records() {
        let row: Vec<i64> = (0..12).map(|i| 1000 + 500 * i).collect();
        let timers: Vec<i64> = (0..12).map(|i| 100 * i).collect();
        let result = parts(json!({"body": {"mouth": {"temp_cur": 5000, "wetness": 1}},
            "temp_cur": row, "temp_conv": row, "frostbite_timer": timers}));
        let mouth = result[6];
        assert_eq!(
            (mouth.centi_c, mouth.frostbite_timer, mouth.wetness),
            (3200, 300, 100)
        );
        assert_eq!(result[10].centi_c, 4000);
        assert!(read(&json!({"temp_cur": [1], "temp_conv": [1], "frostbite_timer": [1]})).is_err());
    }

    /// Only the effect marks a frostbitten part that is warming up, and only
    /// while its timer is between zero and the level of frostbite.
    #[test]
    fn the_recovery_effect_marks_a_part() {
        let result = parts(json!({"body": {
            "hand_l": {"frostbite_timer": 2000},
            "hand_r": {"frostbite_timer": 3700},
        }, "effects": {"frostbite_recovery": {"6": {}, "7": {}}}}));
        assert!(result[7].recovering);
        assert!(!result[8].recovering);
    }

    #[test]
    fn normal_and_missing_values_give_nothing() {
        for player in [
            json!({}),
            json!({"body": {"torso": {"temp_cur": 5000, "frostbite_timer": 0, "wetness": 0}}}),
        ] {
            assert!(read(&player).unwrap().is_none(), "{player}");
        }
        assert!(read(&json!({"body": {"torso": {"temp_cur": "cold"}}})).is_err());
    }
}
