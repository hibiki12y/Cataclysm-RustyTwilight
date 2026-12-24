//! BN submap graffiti and overmap records (`radios`, `tracked_vehicles`,
//! `scent_traces`) for `b-map-records` (`B10:marks`, `B12:records`).

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::offset;
use crate::Point;

/// Maximum UTF-8 bytes allowed for one graffiti text entry.
pub(in crate::world::bn_save) const MAX_GRAFFITI_TEXT: usize = 1024;

/// A BN radio tower record from an overmap's `radios` array.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct RadioTower {
    pub kind: String,
    pub x: i32,
    pub y: i32,
    pub strength: i32,
    pub message: String,
    pub frequency: i32,
}

/// A BN tracked vehicle record from an overmap's `tracked_vehicles` array.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct TrackedVehicle {
    pub id: i32,
    pub x: i32,
    pub y: i32,
    pub name: String,
}

/// A BN overmap scent trace from `scent_traces`.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct ScentTrace {
    pub pos: [i32; 3],
    pub time: i64,
    pub strength: i32,
}

/// Combined overmap-level records preserved across save/restore.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct OvermapRecords {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub radios: Vec<RadioTower>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracked_vehicles: Vec<TrackedVehicle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scent_traces: Vec<ScentTrace>,
}

impl OvermapRecords {
    pub(in crate::world::bn_save) fn is_empty(&self) -> bool {
        self.radios.is_empty() && self.tracked_vehicles.is_empty() && self.scent_traces.is_empty()
    }

    pub(in crate::world::bn_save) fn validate(&self) -> Result<()> {
        ensure!(!self.is_empty(), "empty BN overmap records");
        for radio in &self.radios {
            ensure!(radio.strength >= 0, "negative BN radio strength");
            ensure!(radio.frequency >= 0, "negative BN radio frequency");
        }
        for trace in &self.scent_traces {
            ensure!(trace.strength >= 0, "negative BN scent trace strength");
        }
        Ok(())
    }
}

/// Parse BN submap `graffiti` rows (`[[x, y, "text"], ...]`).
pub(super) fn read_graffiti(
    at: Point,
    rows: Vec<Value>,
    list: &mut Vec<(Point, String)>,
) -> Result<()> {
    for entry in rows {
        let tuple = entry.as_array().context("invalid BN graffiti entry")?;
        ensure!(tuple.len() == 3, "invalid BN graffiti entry length");
        let x: u16 =
            serde_json::from_value(tuple[0].clone()).context("invalid BN graffiti x coordinate")?;
        let y: u16 =
            serde_json::from_value(tuple[1].clone()).context("invalid BN graffiti y coordinate")?;
        let text = tuple[2].as_str().context("invalid BN graffiti text")?;
        ensure!(
            text.len() <= MAX_GRAFFITI_TEXT,
            "BN graffiti text exceeds limit"
        );
        if text.is_empty() {
            continue;
        }
        list.push((offset(at, x, y)?, text.to_owned()));
    }
    Ok(())
}

/// Parse BN overmap `radios`, `tracked_vehicles`, and `scent_traces`.
/// Returns `None` when all three arrays are absent or empty.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::world::bn_save) fn read_overmap_records(
    overmap: &Value,
) -> Result<Option<OvermapRecords>> {
    let mut records = OvermapRecords::default();
    if let Some(radios) = overmap.get("radios").and_then(Value::as_array) {
        for row in radios {
            let kind = row
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("MESSAGE_BROADCAST")
                .to_owned();
            let x = row["x"].as_i64().context("invalid BN radio x")? as i32;
            let y = row["y"].as_i64().context("invalid BN radio y")? as i32;
            let strength = row.get("strength").and_then(Value::as_i64).unwrap_or(0) as i32;
            let message = row
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let frequency = row.get("frequency").and_then(Value::as_i64).unwrap_or(0) as i32;
            records.radios.push(RadioTower {
                kind,
                x,
                y,
                strength,
                message,
                frequency,
            });
        }
    }
    if let Some(vehicles) = overmap.get("tracked_vehicles").and_then(Value::as_array) {
        for row in vehicles {
            let id = row["id"]
                .as_i64()
                .context("invalid BN tracked vehicle id")? as i32;
            let x = row["x"].as_i64().context("invalid BN tracked vehicle x")? as i32;
            let y = row["y"].as_i64().context("invalid BN tracked vehicle y")? as i32;
            let name = row
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            records
                .tracked_vehicles
                .push(TrackedVehicle { id, x, y, name });
        }
    }
    if let Some(traces) = overmap.get("scent_traces").and_then(Value::as_array) {
        for row in traces {
            let pos: [i32; 3] =
                serde_json::from_value(row["pos"].clone()).context("invalid BN scent trace pos")?;
            let time = row.get("time").and_then(Value::as_i64).unwrap_or(0);
            let strength = row.get("strength").and_then(Value::as_i64).unwrap_or(0) as i32;
            records.scent_traces.push(ScentTrace {
                pos,
                time,
                strength,
            });
        }
    }
    if records.is_empty() {
        return Ok(None);
    }
    records.validate()?;
    Ok(Some(records))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Checks: BN submap `graffiti` preserves Unicode, quoted and multiline
    /// text in reading order, skips empty strings, and rejects malformed rows.
    /// Why: B10:marks requires reading graffiti back at its exact square.
    /// How: parse valid and invalid graffiti JSON rows via `read_graffiti`.
    #[test]
    fn graffiti_parses_unicode_and_rejects_bad_rows() {
        let mut list = Vec::new();
        read_graffiti(
            Point { x: 0, y: 0 },
            vec![
                json!([1, 0, "THE DEAD WALK"]),
                json!([2, 1, "낙서 \"quoted\"\nsecond line"]),
                json!([3, 0, ""]),
            ],
            &mut list,
        )
        .unwrap();
        assert_eq!(
            list,
            vec![
                (Point { x: 1, y: 0 }, "THE DEAD WALK".to_owned()),
                (
                    Point { x: 2, y: 1 },
                    "낙서 \"quoted\"\nsecond line".to_owned()
                ),
            ]
        );
        assert!(read_graffiti(Point { x: 0, y: 0 }, vec![json!([1, 0])], &mut Vec::new()).is_err());
    }

    /// Checks: `read_overmap_records` omits empty overmaps, round-trips
    /// `radios`, `tracked_vehicles`, and `scent_traces` via serde JSON, and
    /// rejects negative strengths. Why: B12:records must preserve overmap
    /// records cleanly without polluting empty saves. How: parse empty,
    /// populated, and negative-strength overmap JSON.
    #[test]
    fn overmap_records_round_trip_and_validate() {
        assert_eq!(read_overmap_records(&json!({})).unwrap(), None);
        let raw = json!({
            "radios": [{
                "type": "MESSAGE_BROADCAST",
                "x": 10, "y": 20,
                "strength": 150,
                "message": "Survivors at the school",
                "frequency": 7
            }],
            "tracked_vehicles": [{
                "id": 42, "x": 18, "y": 20,
                "name": "Tracked bicycle"
            }],
            "scent_traces": [{
                "pos": [8, 8, 0], "time": 216000, "strength": 300
            }]
        });
        let records = read_overmap_records(&raw).unwrap().expect("records");
        let text = serde_json::to_string(&records).unwrap();
        let back: OvermapRecords = serde_json::from_str(&text).unwrap();
        assert_eq!(back, records);

        let bad = json!({
            "scent_traces": [{"pos": [0, 0, 0], "time": 10, "strength": -5}]
        });
        assert!(read_overmap_records(&bad).is_err());
    }
}
