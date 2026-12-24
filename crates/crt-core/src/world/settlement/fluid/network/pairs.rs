//! JSON keys must be strings, so the grid stores are saved as pairs.

use std::collections::BTreeMap;

use serde::{de::Error, Deserialize, Deserializer, Serializer};

use super::FluidOmt;

type Stores = BTreeMap<FluidOmt, BTreeMap<String, u64>>;

pub(super) fn serialize<S: Serializer>(stores: &Stores, out: S) -> Result<S::Ok, S::Error> {
    out.collect_seq(stores)
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(input: D) -> Result<Stores, D::Error> {
    let rows = Vec::<(FluidOmt, BTreeMap<String, u64>)>::deserialize(input)?;
    let count = rows.len();
    let stores: Stores = rows.into_iter().collect();
    if stores.len() != count {
        return Err(D::Error::custom("duplicate fluid store"));
    }
    Ok(stores)
}
