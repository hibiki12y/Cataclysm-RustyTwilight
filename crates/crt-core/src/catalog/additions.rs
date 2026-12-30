//! Items that BN added after a release of this game. A game keeps the wave
//! that it began with, and an older one knows nothing of them: neither its
//! recipes nor the fingerprints that bind its save.
use crate::{world::gates, Wave};

/// The recipes for these items are as new as they are.
const ITEMS: [(&str, u16); 3] = [
    ("vehicle_ladder", gates::VEH_DECKS),
    ("vehicle_ladder_wood", gates::VEH_DECKS),
    ("vehicle_stairs", gates::VEH_DECKS),
];

/// Whether a game with the rules of `wave` began before the item was there.
pub(crate) fn is_newer(item: &str, wave: Option<Wave>) -> bool {
    ITEMS
        .iter()
        .any(|&(id, first)| id == item && !wave.is_some_and(|w| w.reaches(first)))
}
