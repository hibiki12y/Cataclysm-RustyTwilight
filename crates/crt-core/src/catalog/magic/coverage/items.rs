//! Resolve the spells reachable from an item without making them lessons.
//! A mod can ship only casters, with no spellbooks or Magical Nights files.

use super::{resolve, Catalog, Expansion, Rite, Spells};
use crate::{crafting::RecipeCatalog, gates, UseRule};
use std::collections::{BTreeMap, BTreeSet};

impl Catalog {
    pub(in crate::catalog) fn resolve_item_spells(&mut self) {
        let mut roots = BTreeSet::new();
        let mut devices = false;
        for def in self.item_definitions() {
            for action in def.uses.values() {
                if let UseRule::CastSpell(actor) = &action.rule {
                    roots.insert(actor.spell_id.clone());
                    // BN's fake local gateway alone does not give a vanilla
                    // survivor mana or add a spellbook to the checkpoint.
                    devices |= def.id != "translocation_caster";
                }
            }
        }
        if roots.is_empty() {
            return;
        }
        let mut pending = roots.clone();
        let mut effects = BTreeMap::new();
        let mut names = BTreeSet::new();
        while let Some(id) = pending.pop_first() {
            if !names.insert(id.clone()) {
                continue;
            }
            let Some(spell) = self.spell(&id) else {
                continue;
            };
            pending.extend(self.spell_extras(spell).map(|s| s.id.clone()));
            if let Some(name) = spell.row()["effect_str"].as_str() {
                if let Some(effect) = self.effect_types.get(name) {
                    effects.insert(
                        name.to_owned(),
                        effect.spell_mods.clone().unwrap_or_default(),
                    );
                }
            }
        }
        let pack = Expansion {
            recipes: &RecipeCatalog::default(),
            effects: &effects,
            arcana: Some(self),
            extended: true,
            later: true,
            items: true,
        };
        let mut candidates = Spells::new();
        let mut faults = BTreeMap::new();
        for id in names {
            let Some(spell) = self.spell(&id) else {
                continue;
            };
            let resolved =
                Rite::read(self, spell, true).and_then(|rite| resolve(spell, &pack, rite));
            match resolved {
                Ok(spell) => {
                    candidates.insert(id, spell);
                }
                Err(error) => {
                    faults.insert(id, format!("{error:#}"));
                }
            }
        }
        super::super::chains::validate_items(&mut candidates);
        let mut reachable = BTreeSet::new();
        while let Some(id) = roots.pop_first() {
            if !reachable.insert(id.clone()) {
                continue;
            }
            if let Some(spell) = candidates.get(&id).filter(|s| s.supported()) {
                roots.extend(
                    spell
                        .rules
                        .iter()
                        .flat_map(|r| r.followups.iter())
                        .map(|step| step.id.clone()),
                );
            }
        }
        for (id, spell) in candidates {
            if !reachable.contains(&id)
                || !spell.supported()
                || self.magic.later.spells.contains_key(&id)
                || self
                    .spell(&id)
                    .is_some_and(|s| s.supported() && s.rules.is_some())
            {
                continue;
            }
            self.magic
                .later
                .insert(gates::ITEMS_SPELL_TARGETS, false, spell);
        }
        self.magic.later.devices = devices;
        self.magic.later.faults.extend(faults);
    }

    pub(crate) fn standalone_item_spells(&self) -> bool {
        self.magic.later.devices && !self.spell_progression()
    }
}
