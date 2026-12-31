//! A search previews a fixed set of known squares. Neither the query nor its
//! results belong to the saved map, the replay, or the spectator's chart.
use anyhow::{ensure, Result};
use serde::Serialize;

use crate::{controls::Session, view::screen::unprintable};

/// BN searches terrain within one overmap width of the inspection cursor.
pub(crate) const RADIUS: i32 = 180;

pub(crate) struct MapSearch {
    origin: [i32; 3],
    term: String,
    index: usize,
    hits: Vec<[i32; 3]>,
}

/// The browser needs only the current selection, never a list of coordinates.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct SearchStatus {
    term: String,
    index: usize,
    count: usize,
    origin: [i32; 3],
}

struct Terms<'a> {
    include: Vec<&'a str>,
    exclude: Vec<&'a str>,
}

impl<'a> Terms<'a> {
    fn parse(query: &'a str) -> Result<Self> {
        let mut include = Vec::new();
        let mut exclude = Vec::new();
        for part in query
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
        {
            if let Some(skip) = part.strip_prefix('-') {
                if !skip.trim().is_empty() {
                    exclude.push(skip.trim());
                }
            } else {
                include.push(part);
            }
        }
        ensure!(
            !include.is_empty() || !exclude.is_empty(),
            "empty map search"
        );
        Ok(Self { include, exclude })
    }

    /// BN needs a positive match. Any exclusion vetoes that match.
    fn matches(&self, text: &str) -> bool {
        let lower = text.to_lowercase();
        let contains = |word: &&str| lower.contains(*word);
        self.include.iter().any(contains) && !self.exclude.iter().any(contains)
    }

    fn find(&self, game: &Session, origin @ [x, y, z]: [i32; 3]) -> Vec<[i32; 3]> {
        // Exclusions alone are a valid query, but can never select a square.
        if self.include.is_empty() {
            return Vec::new();
        }
        let language = game.export_language();
        let mut hits =
            language.find_overmap_terrain(&game.mission, origin, RADIUS, |name| self.matches(name));
        // BN also checks the notes in every overmap intersected by this
        // square. A note on unknown terrain reveals only the player's text.
        let in_area = |a: i32, b: i32| a.div_euclid(RADIUS).abs_diff(b.div_euclid(RADIUS)) <= 1;
        hits.extend(
            game.map_notes
                .iter()
                .filter(|note| {
                    note.z == z
                        && in_area(x, note.coord.x)
                        && in_area(y, note.coord.y)
                        && if note.auto {
                            let shown = note.shown(language);
                            self.matches(&format!("{}\n{}", note.text, shown.text))
                        } else {
                            self.matches(&note.text)
                        }
                })
                .map(super::MapNote::position),
        );
        hits.sort_unstable_by_key(|&[tx, ty, _]| {
            // BN sorts by trig_dist even when movement uses square distance.
            // The bounded search area keeps squared distances in u32.
            let (dx, dy) = (tx.abs_diff(x), ty.abs_diff(y));
            (dx * dx + dy * dy, ty, tx)
        });
        hits.dedup();
        hits
    }
}

impl MapSearch {
    pub(crate) fn new(game: &Session, term: &str) -> Result<Box<Self>> {
        ensure!(!term.chars().any(unprintable), "invalid map search");
        let term = term.trim();
        ensure!(term.chars().count() <= 80, "map search too long");
        let lower = term.to_lowercase();
        let query = Terms::parse(&lower)?;
        let origin = game.overmap_center();
        Ok(Box::new(Self {
            origin,
            term: term.to_owned(),
            index: 0,
            hits: query.find(game, origin),
        }))
    }

    pub(super) fn status(&self) -> SearchStatus {
        SearchStatus {
            term: self.term.clone(),
            index: self.index,
            count: self.hits.len(),
            origin: self.origin,
        }
    }

    /// The words, the index of the chosen square and the number of squares.
    pub(crate) fn place(&self) -> (&str, usize, usize) {
        (&self.term, self.index, self.hits.len())
    }

    pub(crate) fn current(&self) -> Option<[i32; 3]> {
        self.hits.get(self.index).copied()
    }

    pub(crate) fn check(&self, term: &str, index: usize) -> Result<()> {
        ensure!(
            self.term == term && self.index == index,
            "map search changed"
        );
        Ok(())
    }

    pub(crate) fn advance(&mut self, previous: bool) -> Result<()> {
        let len = self.hits.len();
        ensure!(len > 0, "no map search results");
        self.index = if previous {
            self.index.checked_sub(1).unwrap_or(len - 1)
        } else {
            (self.index + 1) % len
        };
        Ok(())
    }
}
