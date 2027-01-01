//! An extra spell inherits the main cast's level, clamped by its own
//! bounds. Reject incomplete, cyclic or unreasonably large cast trees.
use super::{Spell, SpellEffect};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct Followup {
    pub id: String,
    #[serde(default)]
    pub hit_self: bool,
    #[serde(default)]
    min_level: u8,
    max_level: Option<i16>,
}
impl Followup {
    pub(crate) fn level(&self, parent: u8, spell: &Spell) -> u8 {
        let limit = self
            .max_level
            .and_then(|n| u8::try_from(n).ok())
            .unwrap_or(spell.level_cap);
        parent.max(self.min_level).min(limit).min(spell.level_cap)
    }
}
fn complete(
    spells: &BTreeMap<String, Spell>,
    spell: &Spell,
    depth: u8,
    remaining: &mut u16,
    items: bool,
) -> bool {
    let Some(rules) = spell.rules.as_ref() else {
        return false;
    };
    if depth > 8 || *remaining == 0 {
        return false;
    }
    *remaining -= 1;
    rules.followups.iter().all(|step| {
        let Some(child) = spells.get(&step.id) else {
            return false;
        };
        step.min_level <= step.level(step.min_level, child)
            && (items && child.supported()
                || matches!(
                    child.effect,
                    Some(
                        SpellEffect::Attack(_)
                            | SpellEffect::Heal
                            | SpellEffect::Recover(_)
                            | SpellEffect::Enchant
                            | SpellEffect::Create
                            | SpellEffect::Noise
                    )
                ))
            && (items || !child.flags.contains("RANDOM_TARGET"))
            && complete(spells, child, depth + 1, remaining, items)
    })
}
pub(super) fn validate(spells: &mut BTreeMap<String, Spell>) {
    validate_chains(spells, false);
}

pub(super) fn validate_items(spells: &mut BTreeMap<String, Spell>) {
    validate_chains(spells, true);
}

fn validate_chains(spells: &mut BTreeMap<String, Spell>, items: bool) {
    let invalid: Vec<_> = spells
        .iter()
        .filter(|(_, s)| s.supported() && !complete(spells, s, 1, &mut 64, items))
        .map(|(id, _)| id.clone())
        .collect();
    for id in invalid {
        let spell = spells.get_mut(&id).expect("collected");
        spell.rules = None;
        spell.effect = None;
    }
}
