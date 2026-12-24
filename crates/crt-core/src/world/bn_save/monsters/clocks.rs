//! Dormant BN monster effects and timers that CRT keeps as records without
//! running their behaviour. Remaining time follows the world clock.

use crate::world::bn_save::BODY;
use crate::world::gates;
use crate::world::survivor_effects::{Dormant, DormantEffect};
use crate::{Catalog, Monster, World, MOVES_PER_TURN};
use std::collections::BTreeSet;

/// Warning when at least one unsupported effect is kept as a record.
pub(in crate::world) const KEPT_EFFECTS: &str =
    "Some unsupported monster effects are kept without their behaviour.";
/// Warning when an effect cannot be kept and is dropped.
pub(in crate::world) const OMITTED_EFFECTS: &str = "Unsupported monster effects were omitted.";
const MAX_DORMANT: usize = 1024;
/// Effects that `combat-conditions` owns on monsters: only permanent forms
/// enter the dormant list.
const RULED: [&str; 6] = [
    "blind",
    "deaf",
    "paralyzepoison",
    "slimed",
    "corroding",
    "tied",
];

/// Record one unhandled monster effect, or emit the omission warning when it
/// cannot be kept (disabled gate, unknown id, invalid fields, duplicate, cap,
/// or a non-permanent `combat-conditions` effect).
pub(super) fn record_dormant(
    list: &mut Vec<Dormant>,
    data: &Catalog,
    row: (&str, &str, u32, u16, bool),
    clocks: bool,
    warnings: &mut BTreeSet<String>,
) {
    let (id, part, seconds, intensity, permanent) = row;
    let allowed = clocks
        && !(RULED.contains(&id) && !permanent)
        && Dormant::defined(data, id)
        && Dormant::plain_id(id)
        && BODY.contains(&part)
        && intensity > 0
        && seconds <= i32::MAX as u32
        && list.len() < MAX_DORMANT
        && !list.iter().any(|e| e.id == id && e.part == part);
    if !allowed {
        warnings.insert(OMITTED_EFFECTS.into());
        return;
    }
    list.push(Dormant {
        id: id.to_owned(),
        part: part.to_owned(),
        intensity,
        seconds,
        permanent,
    });
    warnings.insert(KEPT_EFFECTS.into());
}

/// Check the stored dormant list of a normalized import.
pub(super) fn valid_dormant(list: &[Dormant]) -> bool {
    list.len() <= MAX_DORMANT
        && list.iter().all(|e| {
            Dormant::plain_id(&e.id)
                && BODY.contains(&e.part.as_str())
                && e.intensity > 0
                && e.seconds <= i32::MAX as u32
                && !(RULED.contains(&e.id.as_str()) && !e.permanent)
        })
        && list
            .windows(2)
            .all(|w| (&w[0].id, &w[0].part) < (&w[1].id, &w[1].part))
}

impl World<'_> {
    /// Effects imported onto a monster without CRT behaviour, with remaining
    /// seconds derived from `elapsed_moves`.
    pub fn monster_dormant_effects<'a>(
        &'a self,
        monster: &'a Monster<'a>,
    ) -> impl Iterator<Item = DormantEffect<'a>> + 'a {
        let enabled = self.in_wave(gates::B_MONSTER_CLOCKS);
        let data = self.map.catalog();
        let now = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        let list = enabled
            .then(|| monster.native.as_ref().map(|n| &n.dormant))
            .flatten();
        (1..)
            .zip(list.into_iter().flatten())
            .filter_map(move |(key, e)| {
                let remaining_seconds = e.left(now)?;
                let kind = data.effect_type(&e.id);
                let name = kind.and_then(|kind| {
                    let last = kind.names.len().checked_sub(1)?;
                    let level = usize::from(e.intensity).saturating_sub(1);
                    kind.names.get(level.min(last))
                });
                let name = name.map(String::as_str).filter(|n| !n.is_empty());
                Some(DormantEffect {
                    key,
                    id: &e.id,
                    part: &e.part,
                    intensity: e.intensity,
                    remaining_seconds,
                    name,
                    hidden: kind.is_some() && name.is_none(),
                })
            })
    }
}
