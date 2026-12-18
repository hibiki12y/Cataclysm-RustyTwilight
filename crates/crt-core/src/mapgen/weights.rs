//! Mapgen alternatives are sampled by count without allocating a copy per ticket.

use serde::de::Error;
use serde::{Deserialize, Deserializer};

use crate::random::Random;

#[derive(Debug)]
pub(super) struct Weighted<T> {
    ends: Vec<(u64, T)>,
    total: u64,
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Weighted<T> {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Entry<T> {
            Counted(T, u32),
            Single(T),
        }

        let entries = Vec::<Entry<T>>::deserialize(de)?;
        Self::from_counts(entries.into_iter().map(|entry| match entry {
            Entry::Counted(value, count) => (value, count),
            Entry::Single(value) => (value, 1),
        }))
        .map_err(D::Error::custom)
    }
}

/// Both bare monsters and nested chunks have a default weight of 100.
pub(super) fn weighted_ids<'de, D: Deserializer<'de>>(de: D) -> Result<Weighted<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Entry {
        Id(String),
        Weighted(String, u32),
    }
    Weighted::from_counts(
        Vec::<Entry>::deserialize(de)?
            .into_iter()
            .map(|entry| match entry {
                Entry::Id(id) => (id, 100),
                Entry::Weighted(id, weight) => (id, weight),
            }),
    )
    .map_err(D::Error::custom)
}

impl<T> Weighted<T> {
    pub fn from_counts(entries: impl IntoIterator<Item = (T, u32)>) -> Result<Self, &'static str> {
        let mut total = 0_u64;
        let mut ends = Vec::new();
        for (value, count) in entries {
            if count == 0 {
                return Err("weight must be positive");
            }
            total = total
                .checked_add(u64::from(count))
                .ok_or("weight overflow")?;
            ends.push((total, value));
        }
        if ends.is_empty() {
            return Err("expected at least one alternative");
        }
        Ok(Self { ends, total })
    }

    pub fn pick(&self, rng: &mut Random) -> &T {
        self.ticket(rng.below(self.total))
    }

    fn ticket(&self, roll: u64) -> &T {
        let index = self.ends.partition_point(|(end, _)| *end <= roll);
        &self.ends[index].1
    }

    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.ends.iter().map(|(_, value)| value)
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum Selection {
    Fixed(String),
    Choice { distribution: Weighted<String> },
}

impl Selection {
    pub fn pick(&self, rng: &mut Random) -> &str {
        match self {
            Self::Fixed(s) => s,
            Self::Choice { distribution } => distribution.pick(rng),
        }
    }

    pub fn values(&self) -> impl Iterator<Item = &String> {
        let (single, multi) = match self {
            Self::Fixed(s) => (Some(s), None),
            Self::Choice { distribution } => (None, Some(distribution)),
        };
        single
            .into_iter()
            .chain(multi.into_iter().flat_map(Weighted::values))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Enumerate every ticket instead of using a statistical test for the 2:1:3 split.
    #[test]
    fn weighted_intervals() {
        let bag: Weighted<String> = serde_json::from_str(r#"[["a",2],"b",["c",3]]"#).unwrap();
        assert_eq!(bag.total, 6);
        let tickets: Vec<_> = (0..6).map(|n| bag.ticket(n).as_str()).collect();
        assert_eq!(tickets, ["a", "a", "b", "c", "c", "c"]);
    }

    /// Counted items need one entry each even when the total overflows a u32.
    #[test]
    fn large_weights_do_not_expand() {
        let bag: Weighted<String> = serde_json::from_str(r#"[["a",4294967295],"b"]"#).unwrap();
        assert_eq!(bag.ends.len(), 2);
        assert_eq!(bag.ticket(u64::from(u32::MAX)), "b");
    }
}
