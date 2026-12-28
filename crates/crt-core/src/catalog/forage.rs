//! BN `harvest_by_season` of terrain and furniture: what a plant gives in each
//! season. The loaders are `mapdata.cpp` and `harvest.cpp`.

use anyhow::Result;
use serde::Serialize;
use serde_json::Value;
use std::ops::RangeInclusive;

use super::{Catalog, Definition};
use crate::{fingerprint::Fingerprint, Season};

/// Numbers of items are held in thousandths, which holds every value of BN.
const UNIT: f64 = 1000.;
const SEASONS: [&str; 4] = ["spring", "summer", "autumn", "winter"];
/// The `examine_action` ids that pick the plant itself.
pub(crate) const PICKING: [&str; 5] = [
    "harvest_ter",
    "harvest_ter_nectar",
    "harvest_furn",
    "harvest_furn_nectar",
    "tree_hickory",
];
/// The other `examine_action` ids that a forage job answers.
const OTHER_ACTIONS: [&str; 5] = [
    "shrub_wildveggies",
    "tree_maple",
    "tree_maple_tapped",
    "flower_dahlia",
    "flower_poppy",
];

/// One entry of a harvest list.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct Yield {
    pub drop: String,
    /// Least and most without skill, in thousandths.
    base: [i32; 2],
    /// Added for each level of survival, in thousandths.
    scale: [i32; 2],
    max: u32,
    pub no_auto_pickup: bool,
}

impl Yield {
    /// BN reads a pair or one number for both, and swaps a reversed pair.
    fn pair(value: &Value, or: i32) -> [i32; 2] {
        let number = |v: &Value| v.as_f64().map(|n| (n * UNIT).round() as i32);
        let both = match value.as_array() {
            Some(pair) => (pair.first().and_then(number), pair.get(1).and_then(number)),
            None => (number(value), number(value)),
        };
        let (a, b) = (both.0.unwrap_or(or), both.1.unwrap_or(or));
        [a.min(b), a.max(b)]
    }

    fn read(v: &Value) -> Option<Self> {
        v.is_object().then_some(Self {
            drop: v["drop"].as_str().unwrap_or("null").to_owned(),
            base: Self::pair(&v["base_num"], 1000),
            scale: Self::pair(&v["scale_num"], 0),
            max: v["max"]
                .as_u64()
                .map_or(1000, |n| u32::try_from(n.max(1)).unwrap_or(u32::MAX)),
            no_auto_pickup: v["no_auto_pickup"].as_bool().unwrap_or(false),
        })
    }

    fn bounds(&self, skill: u8) -> [f64; 2] {
        [0, 1].map(|i| {
            f64::from(self.base[i]) / UNIT + f64::from(skill) * f64::from(self.scale[i]) / UNIT
        })
    }

    fn count(&self, amount: f64) -> u32 {
        amount.round().clamp(0., f64::from(self.max)) as u32
    }

    /// The number of items for a survival level and a die from 0 to below 1:
    /// BN `min(max, round(rng_float(lo, hi)))`.
    pub(crate) fn amount(&self, skill: u8, die: f64) -> u32 {
        let [low, high] = self.bounds(skill);
        self.count(low + die * (high - low))
    }

    /// The extended description uses the endpoints without drawing a die.
    fn range(&self, skill: u8) -> Option<RangeInclusive<u32>> {
        let [low, high] = self.bounds(skill).map(|n| self.count(n));
        (high != 0).then_some(low..=high)
    }
}

/// Spring, summer, autumn and winter.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Seasons(pub [Vec<Yield>; 4]);

impl Seasons {
    /// Replace only the seasons that one layer of `copy-from` names.
    pub(super) fn apply(&mut self, rows: &[Value]) {
        for row in rows {
            let list: Vec<_> = row["entries"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Yield::read)
                .collect();
            for name in row["seasons"].as_array().into_iter().flatten() {
                if let Some(i) = SEASONS.iter().position(|s| name == s) {
                    self.0[i].clone_from(&list);
                }
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.iter().all(Vec::is_empty)
    }
}

/// Seasons with one harvest list and the item counts possible at this skill.
#[derive(Debug, Eq, PartialEq)]
pub struct SeasonalHarvest<'a> {
    pub seasons: Vec<Season>,
    pub drops: Vec<(&'a str, RangeInclusive<u32>)>,
}

impl Definition {
    /// Group matching terrain or furniture harvests in calendar order as in
    /// BN's extended description. Omit drops the survivor cannot obtain.
    pub fn seasonal_harvest(&self, survival: u8) -> impl Iterator<Item = SeasonalHarvest<'_>> {
        let year = [
            Season::Spring,
            Season::Summer,
            Season::Autumn,
            Season::Winter,
        ];
        let lists = &self.site.harvest.0;
        lists.iter().enumerate().filter_map(move |(i, list)| {
            if list.is_empty() || lists[..i].contains(list) {
                return None;
            }
            let drops: Vec<_> = list
                .iter()
                .filter_map(|entry| Some((entry.drop.as_str(), entry.range(survival)?)))
                .collect();
            if drops.is_empty() {
                return None;
            }
            let seasons = year
                .into_iter()
                .zip(lists)
                .filter_map(|(season, other)| (list == other).then_some(season))
                .collect();
            Some(SeasonalHarvest { seasons, drops })
        })
    }
}

impl Catalog {
    /// Extend the site rules by the harvest lists and the examine actions of
    /// plants. Older games neither use nor record them.
    pub(crate) fn forage_hash(&self, site: u64) -> Result<u64> {
        let mut hash = Fingerprint::new();
        hash.record(&("forage", site))?;
        for table in [&self.terrain, &self.furniture] {
            for (name, entry) in &table.entries {
                let examine =
                    entry.site.examine.as_deref().filter(|action| {
                        PICKING.contains(action) || OTHER_ACTIONS.contains(action)
                    });
                if examine.is_some() || !entry.site.harvest.is_empty() {
                    hash.record(&(name, examine, &entry.site.harvest))?;
                }
            }
        }
        Ok(hash.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(value: Value) -> Yield {
        Yield::read(&value).unwrap()
    }

    /// What: the number of items of one entry. Why: BN rounds a real die half
    /// away from zero and then caps it. How: fixed dice with the bounds of BN
    /// lists, worked out by hand.
    #[test]
    fn amounts_follow_bn() {
        let apple = entry(json!({"drop":"apple","base_num":[2,5],"scale_num":[0,0.5]}));
        for (skill, die, want) in [
            (0, 0., 2),
            (0, 0.16, 2),
            (0, 0.17, 3),
            (0, 0.5, 4),
            (0, 0.99, 5),
            (10, 0.5, 6),
            (10, 0.99, 10),
        ] {
            assert_eq!(apple.amount(skill, die), want, "{skill} {die}");
        }
        let seeds = entry(json!({"drop":"s","base_num":[1,2],"scale_num":[0,0.25]}));
        assert_eq!(seeds.amount(10, 0.99), 4);
        let rare = entry(json!({"drop":"r","base_num":[-2,1],"max":1}));
        assert_eq!((rare.amount(0, 0.), rare.amount(0, 0.99)), (0, 1));
        let capped = entry(json!({"drop":"c","base_num":[5,12],"max":3}));
        assert_eq!((capped.amount(0, 0.), capped.amount(9, 0.9)), (3, 3));
        assert_eq!(entry(json!({"drop":"x","base_num":4})).amount(0, 0.9), 4);
        assert_eq!(
            entry(json!({"drop":"x","base_num":[5,2]})),
            entry(json!({"drop":"x","base_num":[2,5]}))
        );
    }

    /// Compare a real walnut tree across skill levels and check the limits
    /// that keep impossible drops and over-cap amounts out of the preview.
    #[test]
    fn seasonal_harvest_groups_matching_lists_and_scales_with_survival() {
        use Season::*;
        let data = crate::catalog::checkout::data();
        let tree = data.terrain("t_tree_walnut").unwrap();
        for (skill, most) in [(0, 12), (1, 13), (10, 17)] {
            assert_eq!(
                tree.seasonal_harvest(skill).collect::<Vec<_>>(),
                [
                    SeasonalHarvest {
                        seasons: vec![Spring, Summer, Winter],
                        drops: vec![("stick_long", 1..=2)],
                    },
                    SeasonalHarvest {
                        seasons: vec![Autumn],
                        drops: vec![("walnut", 5..=most), ("stick_long", 1..=2)],
                    },
                ]
            );
        }
        let rare = entry(json!({"drop":"r","base_num":[-2,0],"scale_num":[0,0.5],"max":2}));
        assert_eq!(rare.range(0), None);
        assert_eq!(rare.range(1), Some(0..=1));
        assert_eq!(rare.range(10), Some(0..=2));
        assert_eq!(
            entry(json!({"drop":"c","base_num":[5,12],"max":3})).range(0),
            Some(3..=3)
        );
        assert!(data
            .terrain("t_tree_walnut_harvested")
            .unwrap()
            .seasonal_harvest(10)
            .next()
            .is_none());
    }

    /// What: a child changes only the seasons that it names. Why: BN assigns
    /// each season of `harvest_by_season` on top of `copy-from`. How: apply two
    /// layers, then an empty one.
    #[test]
    fn layers_replace_named_seasons() {
        let mut seasons = Seasons::default();
        seasons.apply(&[json!({"seasons":["spring","autumn"],"entries":[{"drop":"a"}]})]);
        seasons.apply(&[json!({"seasons":["autumn"],"entries":[{"drop":"b"}]})]);
        seasons.apply(&[]);
        let drops = |i: usize| -> Vec<_> { seasons.0[i].iter().map(|y| &*y.drop).collect() };
        assert_eq!(
            [drops(0), drops(1), drops(2), drops(3)],
            [vec!["a"], vec![], vec!["b"], vec![]]
        );
    }

    /// What: the shipped data gives the lists that the jobs expect. Why: a
    /// reader that drops a member loses plants without an error. How: look at
    /// known tiles of the checkout and at every drop and regrowth target.
    #[test]
    fn the_shipped_lists() {
        let data = crate::catalog::checkout::data();
        let drops =
            |list: &[Yield]| -> Vec<String> { list.iter().map(|y| y.drop.clone()).collect() };
        let apple = &data.terrain("t_tree_apple").unwrap().site.harvest.0;
        assert_eq!(drops(&apple[2]), ["apple", "stick_long"]);
        assert!(apple[2][1].no_auto_pickup && !apple[2][0].no_auto_pickup);
        for season in [0, 1, 3] {
            assert_eq!(drops(&apple[season]), ["stick_long"]);
        }
        let berry = &data.terrain("t_shrub_blueberry").unwrap().site.harvest.0;
        assert_eq!(berry.iter().map(Vec::len).collect::<Vec<_>>(), [2, 0, 0, 0]);
        for table in [&data.terrain, &data.furniture] {
            let exists = |id: &str| table.entries.contains_key(id);
            for (name, entry) in &table.entries {
                for found in entry.site.harvest.0.iter().flatten() {
                    assert!(data.item_definition(&found.drop).is_some(), "{name}");
                }
                if entry.flags.contains("HARVESTED") {
                    let next = entry.site.transforms_into.as_deref();
                    assert!(next.is_some_and(exists), "{name}");
                }
            }
        }
    }
}
