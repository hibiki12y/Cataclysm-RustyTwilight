//! Serde helpers for `BTreeMap<String, Arc<T>>` with an identical JSON object
//! representation to `BTreeMap<String, T>` (zero `serde/rc` feature needed).

use std::{collections::BTreeMap, sync::Arc};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub(crate) fn serialize<S, T>(
    map: &BTreeMap<String, Arc<T>>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
    T: Serialize,
{
    serializer.collect_map(map.iter().map(|(k, v)| (k.as_str(), v.as_ref())))
}

pub(crate) fn deserialize<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, Arc<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let raw = BTreeMap::<String, T>::deserialize(deserializer)?;
    Ok(raw.into_iter().map(|(k, v)| (k, Arc::new(v))).collect())
}
