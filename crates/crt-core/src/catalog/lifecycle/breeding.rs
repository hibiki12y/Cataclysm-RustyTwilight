//! monster::try_reproduce and monster::reproduce: the reproduction data of a
//! species and the rules that need no world.
use super::super::food::duration;
use crate::random::Random;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;

const DAY: u64 = 86_400;
const SEASONS: [&str; 4] = ["SPRING", "SUMMER", "AUTUMN", "WINTER"];

/// mtype's reproduction members. A child record keeps each member that it
/// does not name, and `baby_flags` is replaced as a whole.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Breeding {
    /// A `reproduction` object was read somewhere along the inheritance.
    reproduces: bool,
    pub(crate) count: u32,
    /// Time between two dates, before the animal scaling.
    pub(crate) seconds: Option<u64>,
    pub(crate) monster: Option<String>,
    pub(crate) egg: Option<String>,
    pub(crate) seasons: Vec<String>,
    /// The members of rows along the inheritance that could not be read.
    #[serde(skip)]
    pub(crate) left_out: BTreeSet<String>,
}

/// The id that a member names, or nothing for BN's null ids.
fn id(value: &Value) -> Option<Option<String>> {
    let text = value.as_str()?;
    Some((!matches!(text, "" | "null" | "mon_null")).then(|| text.to_owned()))
}

/// JsonIn::get_int: any number, without its fraction.
fn whole(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| Some(value.as_f64()? as i64))
}

impl Breeding {
    /// A campaign of an earlier release loads its mods before its save, and
    /// that release read none of these members. So one that cannot be read
    /// keeps its earlier value and is named in `left_out`.
    pub(super) fn apply(&mut self, row: &Value) {
        let mut unread = Vec::new();
        if let Some(rule) = row.get("reproduction") {
            if let Some(n) = rule.get("baby_count") {
                // BN starts at -1 and reports a count below one as an error.
                match whole(n) {
                    Some(n) => self.count = n.clamp(0, i64::from(u16::MAX)) as u32,
                    None => unread.push("reproduction.baby_count"),
                }
            }
            if let Some(timer) = rule.get("baby_timer") {
                let seconds = if timer.is_number() {
                    whole(timer).and_then(|days| days.checked_mul(DAY as i64))
                } else {
                    duration(timer)
                };
                // BN only reports a time that is not positive; it never breeds.
                match seconds {
                    Some(seconds) => self.seconds = u64::try_from(seconds).ok(),
                    None => unread.push("reproduction.baby_timer"),
                }
            }
            if let Some(value) = rule.get("baby_monster") {
                match id(value) {
                    Some(monster) => self.monster = monster,
                    None => unread.push("reproduction.baby_monster"),
                }
            }
            if let Some(value) = rule.get("baby_egg") {
                match id(value) {
                    Some(egg) => self.egg = egg,
                    None => unread.push("reproduction.baby_egg"),
                }
            }
            self.reproduces = true;
        }
        if let Some(flags) = row.get("baby_flags") {
            match serde_json::from_value(flags.clone()) {
                Ok(seasons) => self.seasons = seasons,
                Err(_) => unread.push("baby_flags"),
            }
        }
        if !unread.is_empty() {
            let owner = row["id"].as_str().or_else(|| row["abstract"].as_str());
            let owner = owner.unwrap_or("monster");
            self.left_out
                .extend(unread.iter().map(|member| format!("{owner}: {member}")));
        }
    }

    /// The species keeps a date of its next offspring. NO_BREED species do
    /// too, though they bear nothing.
    pub(crate) fn dated(&self) -> bool {
        self.seconds.is_some_and(|s| s > 0)
    }

    /// Whether a date leads to young, as monster::reproduces says.
    pub(crate) fn bears(&self) -> bool {
        self.reproduces
            && self.dated()
            && self.count > 0
            && (self.monster.is_some() || self.egg.is_some())
    }

    /// baby_timer_scaling in seconds. ANIMAL species follow the world
    /// option: zero matches the length of the season, whole days, one at least.
    pub(crate) fn interval(&self, animal: bool, scaling: i64, season_days: u8) -> Option<u64> {
        let seconds = self.seconds.filter(|&s| s > 0)?;
        if !animal {
            return Some(seconds);
        }
        let days = seconds / DAY;
        let scaled = if scaling == 0 {
            // calendar::season_ratio is a float over the fourteen-day season.
            (days as f32 * (f32::from(season_days) / 14.0)).ceil() as u64
        } else {
            (days as f64 * scaling.max(0) as f64 / 100.0).ceil() as u64
        };
        Some(scaled.max(1).saturating_mul(DAY))
    }

    /// Whether a date in this calendar second allows young.
    pub(crate) fn in_season(&self, second: u64, season_days: u8) -> bool {
        let named = |s: &String| SEASONS.contains(&s.as_str());
        if !self.seasons.iter().any(named) {
            return true;
        }
        let now = SEASONS[(second / DAY / u64::from(season_days) % 4) as usize];
        self.seasons.iter().any(|s| s == now)
    }

    /// One call of try_reproduce: walk every date from `next` to `now` and
    /// return the next date and those that produced young. The sex is rolled
    /// once, and the odds fall from 1 to 1 in 3, 5, 7 and so on. All times
    /// have the unit of `interval`; `second` turns one into a calendar second.
    pub(crate) fn litters(
        &self,
        mut next: u64,
        now: u64,
        interval: u64,
        season_days: u8,
        second: impl Fn(u64) -> u64,
        rolls: &mut Random,
    ) -> (u64, Vec<u64>) {
        let female = rolls.below(2) == 0;
        let mut born = Vec::new();
        let mut chance = 1;
        while next <= now && interval > 0 {
            if female && self.in_season(second(next), season_days) && rolls.below(chance) == 0 {
                born.push(next);
            }
            chance += 2;
            let Some(later) = next.checked_add(interval) else {
                // No date after this one fits the clock.
                return (u64::MAX, born);
            };
            next = later;
        }
        (next, born)
    }

    /// reproduce: one to `count` young. A well-fed parent raises the most by
    /// 30 percent and rolls the fraction.
    pub(crate) fn litter_size(&self, well_fed: bool, rolls: &mut Random) -> u32 {
        let mut most = self.count;
        if well_fed {
            let exact = most as f32 * 1.3_f32;
            most = exact as u32;
            let percent = ((exact - most as f32) * 100.0) as u64;
            if rolls.below(100) < percent {
                most += 1;
            }
        }
        1 + rolls.below(u64::from(most.max(1))) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(rows: &[Value]) -> Breeding {
        let mut rule = Breeding::default();
        for row in rows {
            rule.apply(row);
        }
        rule
    }

    /// Check the member-wise inheritance of BN's optional reader: a child
    /// that names one member keeps the others, and both timer forms read.
    #[test]
    fn child_records_keep_unnamed_members() {
        let rule = read(&[
            json!({ "reproduction": { "baby_monster": "mon_a", "baby_count": 3, "baby_timer": 9 },
                    "baby_flags": [ "SPRING" ] }),
            json!({ "reproduction": { "baby_timer": "36 h" }, "baby_flags": [ "WINTER" ] }),
        ]);
        assert_eq!(rule.monster.as_deref(), Some("mon_a"));
        assert_eq!((rule.count, rule.seconds), (3, Some(36 * 3600)));
        assert_eq!(rule.seasons, ["WINTER"]);
        assert!(rule.bears());
        assert!(!read(&[json!({ "baby_flags": [ "WINTER" ] })]).dated());
    }

    /// JsonIn::get_int takes a fraction or an exponent and drops what is
    /// below one. A member of another type keeps the value before it.
    #[test]
    fn numbers_read_as_bn_and_others_are_left_out() {
        let rule = read(&[
            json!({ "id": "a", "reproduction": { "baby_count": 1e1, "baby_timer": 2.5 } }),
            json!({ "id": "b", "reproduction": { "baby_count": "2", "baby_timer": true },
                    "baby_flags": 1 }),
        ]);
        assert_eq!((rule.count, rule.seconds), (10, Some(2 * DAY)));
        let named = [
            "b: baby_flags",
            "b: reproduction.baby_count",
            "b: reproduction.baby_timer",
        ];
        assert!(rule.left_out.iter().eq(named));
    }

    /// The intervals BN measured for a 30-day season: chicken 2 to 5 days,
    /// grouse 6 to 13, dog 270 to 579 and cow 343 to 735.
    #[test]
    fn animal_intervals_follow_the_season_length() {
        for (days, scaled) in [(2, 5), (6, 13), (270, 579), (343, 735)] {
            let rule = read(&[json!({ "reproduction": { "baby_timer": days } })]);
            assert_eq!(rule.interval(true, 0, 30), Some(scaled * DAY));
            assert_eq!(rule.interval(false, 0, 30), Some(days * DAY));
        }
        let rule = read(&[json!({ "reproduction": { "baby_timer": 3 } })]);
        assert_eq!(rule.interval(true, 50, 30), Some(2 * DAY));
        assert_eq!(rule.interval(true, 1, 30), Some(DAY));
    }

    /// A date outside the named seasons bears nothing but still raises the
    /// odds of the later ones. Seasons run spring to winter from turn zero.
    #[test]
    fn seasons_filter_dates_and_odds_fall() {
        let rule = read(&[json!({ "reproduction": { "baby_timer": 1 },
                                  "baby_flags": [ "SUMMER" ] })]);
        assert!(!rule.in_season(0, 30) && rule.in_season(30 * DAY, 30));
        assert!(!rule.in_season(60 * DAY, 30) && !rule.in_season(120 * DAY, 30));
        // Spring only: a female passes thirty dates with nothing, then every
        // summer date faces odds of at least 1 in 61.
        let (next, born) = rule.litters(0, 29 * DAY, DAY, 30, |s| s, &mut Random(1));
        assert_eq!((next, born), (30 * DAY, vec![]));
        let sizes: Vec<_> = (0..64)
            .map(|seed| {
                let rule = read(&[json!({ "reproduction": { "baby_timer": 1 } })]);
                rule.litters(0, 9 * DAY, DAY, 30, |s| s, &mut Random(seed))
                    .1
            })
            .collect();
        // A female always bears at the first date, a male never.
        assert!(sizes.iter().all(|b| b.first().map_or(true, |&d| d == 0)));
        assert!(sizes.iter().any(Vec::is_empty) && sizes.iter().any(|b| !b.is_empty()));
        let total: usize = sizes.iter().map(Vec::len).sum();
        // Ten dates give 2.13 litters on average to a female, not ten.
        assert!((30..110).contains(&total), "{total}");
    }

    /// A count that does not fit a litter is cut, and the walk over dates
    /// ends at the last date that the clock can hold.
    #[test]
    fn extreme_values_end() {
        let rule = read(&[json!({ "reproduction": { "baby_count": 4_294_967_296_i64 } })]);
        assert_eq!(rule.count, u32::from(u16::MAX));
        assert!(rule.litter_size(true, &mut Random(3)) > 0);
        let end = rule.litters(u64::MAX - 5, u64::MAX, 2, 30, |s| s % DAY, &mut Random(0));
        assert_eq!(end.0, u64::MAX);
    }

    /// The litter is one to `count`, and 30 percent more when well fed.
    #[test]
    fn well_fed_parents_have_larger_litters() {
        let rule = read(&[json!({ "reproduction": { "baby_count": 4 } })]);
        let most = |fed| {
            (0..400)
                .map(|seed| rule.litter_size(fed, &mut Random(seed)))
                .max()
                .unwrap()
        };
        assert_eq!((most(false), most(true)), (4, 6));
    }
}
