//! What a shovel does to a tile: BN `digging_results`, `fill_result` and
//! `fill_minutes`. Only the jobs of the gate `W_DIG` read them, so they stay
//! outside the hashes of a save.

use serde_json::Value;

/// BN `map_dig_info` of a tile that can be dug.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Dig {
    /// The least DIG quality.
    pub min: i16,
    pub result: String,
    pub minutes: u32,
    /// An item group of BN: its id or its entries.
    pub items: Value,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Earth {
    pub dig: Option<Dig>,
    /// What filling makes of the tile.
    pub fill: Option<String>,
    minutes: Option<u32>,
}

impl Earth {
    pub fn fill_minutes(&self) -> u32 {
        self.minutes.unwrap_or(15)
    }

    /// Each member that `v` leaves out stays as it is inherited.
    pub(super) fn read_dig(&mut self, v: &Value) {
        let old = self.dig.take();
        let text = |key: &str| v[key].as_str().map(str::to_owned);
        let number = |key: &str| v[key].as_i64();
        let result = text("result_ter").or_else(|| old.as_ref().map(|d| d.result.clone()));
        self.dig = result.filter(|id| id != "t_null").map(|result| Dig {
            result,
            min: number("digging_min")
                .and_then(|n| i16::try_from(n).ok())
                .or_else(|| old.as_ref().map(|d| d.min))
                .unwrap_or(0),
            minutes: number("num_minutes")
                .and_then(|n| u32::try_from(n).ok())
                .or_else(|| old.as_ref().map(|d| d.minutes))
                .unwrap_or(0),
            items: v
                .get("items")
                .cloned()
                .or_else(|| old.map(|d| d.items))
                .unwrap_or_else(|| "digging_soil_loam_200L".into()),
        });
    }

    pub(super) fn read_fill(&mut self, result: Option<&str>, minutes: Option<u32>) {
        if let Some(id) = result {
            self.fill = (id != "t_null").then(|| id.to_owned());
        }
        self.minutes = minutes.or(self.minutes);
    }
}
