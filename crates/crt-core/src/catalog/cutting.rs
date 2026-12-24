//! The blocks `hacksaw`, `boltcut` and `oxytorch` of terrain and furniture, as
//! BN's `activity_data_ter` and `activity_data_furn` read them. No world.

use std::collections::BTreeSet;

use anyhow::{bail, ensure, Result};
use serde::Serialize;
use serde_json::Value;

use super::{duration, Catalog};
use crate::{fingerprint::Fingerprint, map::Cell, random::Random};

/// The longest block: its BN moves must still be an `int`.
const MOST_SECONDS: i64 = (i32::MAX / 100) as i64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Blade {
    Hacksaw,
    BoltCutters,
    Torch,
}

/// What one tool does to one tile.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Cut {
    pub seconds: u32,
    /// None: the furniture goes away. Terrain always names a result.
    pub result: Option<String>,
    pub yields: Vec<Yield>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct Yield {
    pub item: String,
    pub min: u32,
    pub max: u32,
}

impl Yield {
    /// BN `activity_byproduct::roll`. A fixed count draws nothing.
    pub(crate) fn roll(&self, rolls: &mut Random) -> u32 {
        match self.max - self.min {
            0 => self.min,
            span => self.min + rolls.below(u64::from(span) + 1) as u32,
        }
    }

    /// `count` is a number or a range. A missing one gives nothing.
    fn read(v: &Value) -> Result<Self, String> {
        let Some(item) = v["item"].as_str() else {
            return Err("a by-product without an item".into());
        };
        let number = |v: &Value| v.as_i64().map(|n| n.clamp(0, i64::from(u16::MAX)) as u32);
        let count = &v["count"];
        let (min, max) = match (number(count), count.as_array()) {
            (Some(n), _) => (n, n),
            (None, Some(range)) => match (
                range.first().and_then(number),
                range.get(1).and_then(number),
            ) {
                (Some(a), Some(b)) => (a.min(b), a.max(b)),
                _ => return Err(format!("invalid count of {item}")),
            },
            (None, None) => (0, 0),
        };
        Ok(Self {
            item: item.to_owned(),
            min,
            max,
        })
    }
}

/// A block that BN would refuse must not stop the games that never read it.
type Reading = Result<Cut, String>;

fn read(v: &Value) -> Reading {
    let seconds = match v.get("duration") {
        None => 1,
        // A bare number is a number of turns, unlike in food.
        Some(value) => value
            .as_i64()
            .or_else(|| duration(value))
            .filter(|n| (1..=MOST_SECONDS).contains(n))
            .ok_or("invalid duration")?,
    };
    let result = match v.get("result") {
        None => None,
        Some(id) => Some(id.as_str().ok_or("invalid result")?),
    };
    let yields = match v.get("byproducts") {
        None => Vec::new(),
        Some(rows) => rows
            .as_array()
            .ok_or("invalid by-products")?
            .iter()
            .map(Yield::read)
            .collect::<Result<_, _>>()?,
    };
    Ok(Cut {
        seconds: seconds as u32,
        result: result.filter(|&id| id != "f_null").map(str::to_owned),
        yields,
    })
}

/// The three blocks of a tile.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Cuts {
    hacksaw: Option<Reading>,
    boltcut: Option<Reading>,
    oxytorch: Option<Reading>,
}

impl Cuts {
    /// BN resets all three on every record, so a `copy-from` child without a
    /// block cannot be cut.
    pub(super) fn read(
        hacksaw: Option<&Value>,
        boltcut: Option<&Value>,
        oxytorch: Option<&Value>,
    ) -> Self {
        Self {
            hacksaw: hacksaw.map(read),
            boltcut: boltcut.map(read),
            oxytorch: oxytorch.map(read),
        }
    }

    fn readings(&self) -> [Option<&Reading>; 3] {
        [
            self.hacksaw.as_ref(),
            self.boltcut.as_ref(),
            self.oxytorch.as_ref(),
        ]
    }

    pub(crate) fn of(&self, blade: Blade) -> Option<&Cut> {
        let [hacksaw, boltcut, oxytorch] = self.readings();
        match blade {
            Blade::Hacksaw => hacksaw,
            Blade::BoltCutters => boltcut,
            Blade::Torch => oxytorch,
        }?
        .as_ref()
        .ok()
    }
}

/// The furniture alone decides if there is any, as in BN.
pub(crate) fn cut(cell: Cell<'_>, blade: Blade) -> Option<&Cut> {
    cell.furniture.unwrap_or(cell.terrain).site.cuts.of(blade)
}

impl Catalog {
    /// Bind what cutting reads to the save, and refuse bad blocks.
    pub(crate) fn cutting_hash(&self, site: u64) -> Result<u64> {
        let mut hash = Fingerprint::new();
        hash.record(&("cutting", site))?;
        let mut none = BTreeSet::new();
        for (table, furniture) in [(&self.terrain, false), (&self.furniture, true)] {
            for (name, entry) in &table.entries {
                let cuts = &entry.site.cuts;
                for reading in cuts.readings().into_iter().flatten() {
                    let cut = match reading {
                        Ok(cut) => cut,
                        Err(why) => bail!("{name}: cannot be cut: {why}"),
                    };
                    let known = match cut.result.as_deref() {
                        Some(id) if furniture => self.furniture(id).is_some(),
                        Some("t_null") => !furniture,
                        Some(id) => self.terrain(id).is_some(),
                        None => furniture,
                    };
                    ensure!(known, "{name}: unknown result of a cut");
                    for y in &cut.yields {
                        ensure!(
                            self.item_definition(&y.item).is_some(),
                            "{name}: unknown by-product {}",
                            y.item
                        );
                        none.insert(y.item.as_str());
                    }
                }
                if cuts.readings().iter().any(Option::is_some) {
                    hash.record(&(name, cuts))?;
                }
            }
        }
        for id in none {
            hash.record(&(id, self.item_definition(id)))?;
        }
        for d in self.item_definitions() {
            if d.use_actions.contains("OXYTORCH") {
                hash.record(&(&d.id, d.charges_per_use, d.tool_capacity, &d.gas_cells))?;
            }
        }
        self.bind_drop_sites(&mut hash)?;
        Ok(hash.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The blocks of the checkout: how many tiles each tool cuts, how long all
    /// of them take and how many by-product rows they have. The numbers are
    /// counted in data/json.
    #[test]
    fn the_checkout_has_the_bn_blocks() {
        let data = crate::catalog::checkout::data();
        let tiles = || {
            let terrain = data.terrain.entries.values();
            terrain.chain(data.furniture.entries.values())
        };
        let count = |blade| {
            let cuts = tiles().filter_map(|t| t.site.cuts.of(blade));
            cuts.fold((0, 0, 0), |(n, seconds, rows), cut| {
                (n + 1, seconds + cut.seconds, rows + cut.yields.len())
            })
        };
        assert_eq!(count(Blade::Hacksaw), (22, 12_840, 36));
        assert_eq!(count(Blade::BoltCutters), (4, 26, 4));
        assert_eq!(count(Blade::Torch), (42, 472, 82));
        assert!(data.cutting_hash(1).is_ok());
    }

    /// BN resets the blocks on every record, so a `copy-from` child without
    /// one cannot be cut and a child with one has only its own. A bad block
    /// stops the game that binds it.
    #[test]
    fn a_child_does_not_inherit_a_block() {
        let tile = |id: &str, extra: Value| {
            let mut t = json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":2});
            for (key, value) in extra.as_object().unwrap() {
                t[key] = value.clone();
            }
            t
        };
        let block = json!({"result":"t_base","duration":"5 seconds"});
        let data = Catalog::from_json(
            &json!([
                tile("t_base", json!({"hacksaw": block, "boltcut": block})),
                tile("t_bare", json!({"copy-from":"t_base"})),
                tile(
                    "t_own",
                    json!({"copy-from":"t_base","boltcut":{"result":"t_bare"}})
                ),
            ])
            .to_string(),
        )
        .unwrap();
        let of = |id: &str, blade| data.terrain(id).unwrap().site.cuts.of(blade).cloned();
        assert!(of("t_base", Blade::Hacksaw).is_some());
        assert_eq!(of("t_bare", Blade::Hacksaw), None);
        assert_eq!(of("t_own", Blade::Hacksaw), None);
        assert_eq!(of("t_own", Blade::BoltCutters).map(|c| c.seconds), Some(1));
        for bad in [
            json!({"result":"t_missing"}),
            json!({"result":"t_bad","duration":0}),
            json!({"result":"t_bad","byproducts":[{"item":"missing","count":1}]}),
            json!({}),
        ] {
            let data =
                Catalog::from_json(&json!([tile("t_bad", json!({"oxytorch": bad}))]).to_string())
                    .unwrap();
            let error = data.cutting_hash(1).unwrap_err().to_string();
            assert!(error.contains("t_bad"), "{error}");
        }
    }

    /// BN reads a fixed count, a range with both ends and nothing at all. It
    /// clamps negative numbers to zero and swaps a reversed range.
    #[test]
    fn counts_follow_the_bn_loader() {
        let count = |v: Value| {
            let y = Yield::read(&v).unwrap();
            (y.min, y.max)
        };
        assert_eq!(count(json!({"item":"x"})), (0, 0));
        assert_eq!(count(json!({"item":"x","count":6})), (6, 6));
        assert_eq!(count(json!({"item":"x","count":-3})), (0, 0));
        assert_eq!(count(json!({"item":"x","count":[9, 7]})), (7, 9));
        assert_eq!(count(json!({"item":"x","count":[-2, 3]})), (0, 3));
    }

    /// A fixed count leaves the dice alone, a range draws once from both ends.
    #[test]
    fn a_fixed_count_draws_nothing() {
        let mut rolls = Random(7);
        let fixed = Yield {
            item: "x".into(),
            min: 4,
            max: 4,
        };
        assert_eq!(fixed.roll(&mut rolls), 4);
        assert_eq!(rolls, Random(7));
        let range = Yield { min: 1, ..fixed };
        let drawn = range.roll(&mut rolls);
        assert_eq!(drawn, 1 + Random(7).below(4) as u32);
    }

    /// One second without a duration, `f_null` removes furniture, and a bad
    /// duration is kept as an error until a game reads it.
    #[test]
    fn blocks_keep_bn_defaults() {
        let cut = read(&json!({"result":"f_null"})).unwrap();
        assert_eq!((cut.seconds, cut.result), (1, None));
        let cut = read(&json!({"result":"t_dirt","duration":"10 minutes"})).unwrap();
        assert_eq!(cut.seconds, 600);
        assert!(read(&json!({"result":"t_dirt","duration":0})).is_err());
        let cut = read(&json!({"result":"t_dirt","duration":9})).unwrap();
        assert_eq!(cut.seconds, 9);
    }
}
