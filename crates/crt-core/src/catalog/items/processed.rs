//! BN item data for the furniture that works on a load for hours: the
//! `milling` slot (`islot_milling`) and the `smoking_result` and `cooks_like`
//! members of a comestible.

use super::members::Members;
use serde_json::Value;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Processed {
    /// The product of a millstone and its charges for each charge put in.
    pub(crate) milling: Option<(String, u32)>,
    /// The product of a smoking rack.
    pub(crate) smoking_result: Option<String>,
}

/// A child record keeps what it does not give itself.
pub(super) fn read(slot: &mut Option<Box<Processed>>, record: Members) {
    let milling = record.get("milling");
    let smoking = record.get("smoking_result").and_then(Value::as_str);
    if milling.is_none() && smoking.is_none() {
        return;
    }
    let data = slot.get_or_insert_with(Default::default);
    if let Some(row) = milling {
        data.milling = row["into"].as_str().map(|into| {
            let rate = row["conversion_rate"].as_u64().unwrap_or(0);
            (into.to_owned(), u32::try_from(rate).unwrap_or(u32::MAX))
        });
    }
    if let Some(id) = smoking {
        data.smoking_result = (!id.is_empty()).then(|| id.to_owned());
    }
}
