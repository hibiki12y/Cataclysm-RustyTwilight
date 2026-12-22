//! Development builds compile the readers and writers of the save types here,
//! once. They are generic, so each test crate and the client would otherwise
//! compile about 20 000 functions of its own.

use crate::{BnSave, WorldSnapshot};
use serde::{de::DeserializeOwned, Serialize};

/// Nothing calls this. It makes the library contain the generic functions, and
/// crates with a low `opt-level` link to them instead of making new copies.
pub fn compile_once(bytes: &[u8]) -> serde_json::Result<()> {
    fn round_trip<T: Serialize + DeserializeOwned>(bytes: &[u8]) -> serde_json::Result<()> {
        let save: T = serde_json::from_slice(bytes)?;
        let save: T = serde_json::from_value(serde_json::to_value(&save)?)?;
        serde_json::to_vec(&save).map(drop)
    }
    round_trip::<WorldSnapshot>(bytes)?;
    round_trip::<BnSave>(bytes)
}
