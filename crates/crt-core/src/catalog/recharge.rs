//! `relic_data.recharge_scheme` of an item type, as BN `relic_recharge`.
use serde_json::Value;

use super::food;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RechargeType {
    Time,
    Solar,
    Pain,
    Hp,
    Fatigue,
    Field,
    Trap,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RechargeReq {
    None,
    Equipped,
    CloseToSkin,
    Sleep,
    Rad,
    Wet,
    Sky,
}

#[derive(Clone, Debug)]
pub(crate) struct Recharge {
    pub(crate) kind: RechargeType,
    pub(crate) req: RechargeReq,
    /// Seconds.
    pub(crate) interval: u64,
    pub(crate) rate: u32,
    pub(crate) intensity: (u32, u32),
    /// The id of the field or the trap that the item eats.
    pub(crate) target: String,
    pub(crate) message: Option<String>,
}

/// An entry that does not read is left out: the item then keeps its charges.
pub(super) fn read(entries: &[Value]) -> Vec<Recharge> {
    entries.iter().filter_map(entry).collect()
}

fn entry(value: &Value) -> Option<Recharge> {
    let kind = match value["type"].as_str()? {
        "time" => RechargeType::Time,
        "solar" => RechargeType::Solar,
        "pain" => RechargeType::Pain,
        "hp" => RechargeType::Hp,
        "fatigue" => RechargeType::Fatigue,
        "field" => RechargeType::Field,
        "trap" => RechargeType::Trap,
        _ => return None,
    };
    let req = match value["req"].as_str().unwrap_or("none") {
        "none" => RechargeReq::None,
        "equipped" => RechargeReq::Equipped,
        "close_to_skin" => RechargeReq::CloseToSkin,
        "sleep" => RechargeReq::Sleep,
        "rad" => RechargeReq::Rad,
        "wet" => RechargeReq::Wet,
        "sky" => RechargeReq::Sky,
        _ => return None,
    };
    let number = |key: &str| u32::try_from(value[key].as_u64().unwrap_or(0)).ok();
    let target = match kind {
        RechargeType::Field => value["field"].as_str()?,
        RechargeType::Trap => value["trap"].as_str()?,
        _ => "",
    };
    let low = number("intensity_min")?;
    Some(Recharge {
        kind,
        req,
        interval: u64::try_from(food::duration(&value["interval"])?)
            .ok()
            .filter(|&n| n > 0)?,
        rate: number("rate")?,
        intensity: (low, number("intensity_max")?.max(low)),
        target: target.to_owned(),
        message: value["message"].as_str().map(str::to_owned),
    })
}

impl super::Catalog {
    pub(crate) fn recharges(&self, item: crate::Item) -> &[Recharge] {
        self.recharges.get(&item).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn has_recharges(&self) -> bool {
        !self.recharges.is_empty()
    }
}
