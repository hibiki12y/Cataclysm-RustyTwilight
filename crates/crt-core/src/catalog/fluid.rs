//! The `fluid_grid` block of furniture that draws from a plumbing network or
//! feeds it (BN `fluid_grid_data`, `data/json/furniture_and_terrain`).

use serde_json::Value;

/// What a piece of plumbed furniture does. Tanks are read as `tank_ml`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum FluidRule {
    /// Gives out one of these liquids of the network.
    Fixture { liquids: Vec<String> },
    /// A powered machine that changes or pumps liquid each period.
    Transformer {
        seconds: u64,
        transforms: Vec<FluidTransform>,
    },
    /// Catches rain. The area is in thousandths of a square metre.
    RainCollector { seconds: u64, area_milli_m2: u64 },
}

/// One batch: the volumes in millilitres that go in and come out.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct FluidTransform {
    pub inputs: Vec<(String, u64)>,
    pub outputs: Vec<(String, u64)>,
}

fn amounts(rows: &Value) -> Option<Vec<(String, u64)>> {
    rows.as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            let ml = u64::try_from(super::weapon::volume_ml(&row["amount"])?).ok()?;
            Some((row["liquid"].as_str()?.to_owned(), ml)).filter(|&(_, ml)| ml > 0)
        })
        .collect()
}

impl FluidRule {
    pub(super) fn read(grid: &Value) -> Option<Self> {
        let config = &grid["transformer"];
        let seconds = || {
            u64::try_from(super::food::duration(&config["tick_interval"])?)
                .ok()
                .filter(|&n| n > 0)
        };
        match grid["role"].as_str()? {
            "fixture" if grid["allow_output"] == true => Some(Self::Fixture {
                liquids: grid["allowed_liquids"]
                    .as_array()?
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect(),
            }),
            "transformer" => Some(Self::Transformer {
                seconds: seconds()?,
                transforms: config["transforms"]
                    .as_array()?
                    .iter()
                    .map(|row| {
                        Some(FluidTransform {
                            inputs: amounts(&row["inputs"])?,
                            outputs: amounts(&row["outputs"])?,
                        })
                    })
                    .collect::<Option<_>>()?,
            }),
            "rain_collector" => {
                let area = config["collector_area_m2"].as_f64()?;
                (area > 0.0 && area < 1e6).then_some(())?;
                Some(Self::RainCollector {
                    seconds: seconds()?,
                    area_milli_m2: (area * 1000.0).round() as u64,
                })
            }
            _ => None,
        }
    }
}
