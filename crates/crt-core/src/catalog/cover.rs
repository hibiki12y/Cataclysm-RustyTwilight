//! What BN `map::shoot` and `map::bash` read of a tile beyond the released
//! break rules: the `ranged` cover values, and `bash` as BN inherits it.

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde_json::Value;

use super::{Bash, Catalog};

/// `bash.ranged` of a tile, BN `ranged_bash_info`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cover {
    /// What the tile takes from a shot. With a minimum of 0 it never breaks.
    pub reduction: [u16; 2],
    /// Replaces the reduction for lasers, which never break a tile.
    pub laser: Option<[u16; 2]>,
    /// The destroy roll must exceed this.
    pub threshold: u16,
    /// Read for the fire rules of burning ammunition.
    pub flammable: bool,
    /// Chance that a shot which was not aimed here meets the tile.
    pub block_percent: u8,
}

/// All of `bash` as BN reads it, member by member through `copy-from`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Breakage {
    pub bash: Option<Bash>,
    pub cover: Option<Cover>,
    /// `items`, an item group. `None` leaves nothing.
    pub drops: Option<Value>,
    /// `sound` is written and empty.
    silent: bool,
    volume: Option<u8>,
    pub fail_volume: Option<u8>,
}

impl Cover {
    fn read(v: &Value) -> Result<Self> {
        let pair = |v: &Value| -> Result<[u16; 2]> {
            let at = |i: usize| {
                v[i].as_u64()
                    .and_then(|n| u16::try_from(n).ok())
                    .context("invalid cover reduction")
            };
            let range = [at(0)?, at(1)?];
            ensure!(range[0] <= range[1], "invalid cover reduction");
            Ok(range)
        };
        let block_percent = match v.get("block_unaimed_chance") {
            None => 100,
            Some(chance) => chance
                .as_str()
                .and_then(|s| s.strip_suffix('%')?.trim().parse::<u8>().ok())
                .filter(|&n| n <= 100)
                .context("cover chance is not a whole percent")?,
        };
        Ok(Self {
            reduction: v.get("reduction").map(pair).transpose()?.unwrap_or([0, 0]),
            laser: v.get("reduction_laser").map(pair).transpose()?,
            threshold: v["destroy_threshold"]
                .as_u64()
                .map_or(0, |n| u16::try_from(n).unwrap_or(u16::MAX)),
            flammable: v["flammable"].as_bool().unwrap_or(false),
            block_percent,
        })
    }
}

impl Breakage {
    /// `bash` is the object after inheritance.
    pub(super) fn read(bash: &Value) -> Self {
        // BN writes a quantity, such as "90 dB".
        let level = |key: &str| {
            let text = bash[key].as_str()?.trim();
            let n: u32 = text.strip_suffix("dB")?.trim().parse().ok()?;
            Some(u8::try_from(n).unwrap_or(u8::MAX))
        };
        Self {
            bash: Bash::read(bash),
            // A malformed row is refused by `Catalog::cover_hash`.
            cover: bash.get("ranged").and_then(|v| Cover::read(v).ok()),
            drops: bash
                .get("items")
                .filter(|v| v.as_array().map_or(true, |rows| !rows.is_empty()))
                .cloned(),
            silent: bash["sound"].as_str() == Some(""),
            volume: level("sound_vol"),
            fail_volume: level("sound_fail_vol"),
        }
    }

    /// How loud the tile is when a blow of this force breaks it, BN
    /// `map::get_sound_volume`.
    pub fn noise(&self, force: u16) -> Option<u8> {
        (!self.silent).then(|| {
            self.volume
                .unwrap_or_else(|| force.saturating_add(20).min(140) as u8)
        })
    }
}

impl Catalog {
    /// Bind what a shot reads: the inherited `bash` of every tile and the
    /// flight tags of guns and ammunition. Only games with the rule use it.
    pub(crate) fn cover_hash(&self, rules: u64) -> Result<u64> {
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&("cover", rules))?;
        for table in [&self.terrain, &self.furniture] {
            for (name, entry) in &table.entries {
                if let Some(source) = entry.site.source.as_object() {
                    if let Some(ranged) = source.get("ranged") {
                        Cover::read(ranged).with_context(|| format!("{name}: cover"))?;
                    }
                    let fields: BTreeMap<&str, &Value> = source
                        .iter()
                        .filter(|(key, _)| !key.starts_with("//"))
                        .map(|(key, value)| (key.as_str(), value))
                        .collect();
                    hash.record(&(name, fields))?;
                }
            }
        }
        self.record_flight_tags(&mut hash)?;
        Ok(hash.finish())
    }
}
