//! A gun, the reload menu and the item returned on shutdown share a
//! single supply. Read-only queries borrow the source until it changes.
use super::Monster;
use crate::MonsterDefinition;
use std::borrow::Cow;
use std::collections::BTreeMap;

type Ammo = BTreeMap<String, u32>;

pub(in crate::world) fn starting_ammo(def: &MonsterDefinition) -> Cow<'_, Ammo> {
    if def.starting_ammo.values().all(|&n| n > 0) {
        return Cow::Borrowed(&def.starting_ammo);
    }
    Cow::Owned(
        def.starting_ammo
            .iter()
            .filter(|(_, &n)| n > 0)
            .map(|(id, &n)| (id.clone(), n))
            .collect(),
    )
}

impl Monster<'_> {
    /// Imported empty weapons stay empty. Newly deployed robots draw
    /// loose rounds from the survivor, and a new form gets its own load.
    pub(in crate::world) fn original_ammo(&self) -> Cow<'_, Ammo> {
        match (&self.native, self.definition) {
            (Some(n), Some(def)) if n.kind() != def.id => starting_ammo(def),
            (Some(n), _) => Cow::Borrowed(&n.robot_ammo),
            (None, Some(def)) if self.deployed_robot() && !def.flags.contains("INTERIOR_AMMO") => {
                Cow::Owned(Ammo::new())
            }
            (None, Some(def)) => starting_ammo(def),
            (None, None) => Cow::Owned(Ammo::new()),
        }
    }

    pub(in crate::world) fn ammunition(&self) -> Cow<'_, Ammo> {
        self.timers
            .robot_ammo
            .as_ref()
            .map(Cow::Borrowed)
            .unwrap_or_else(|| self.original_ammo())
    }

    /// Only store an override if the load differs from its source. An
    /// empty override is significant after the last round has been fired.
    pub(in crate::world) fn set_ammunition(&mut self, ammo: Ammo) {
        self.timers.robot_ammo = (ammo != *self.original_ammo()).then_some(ammo);
    }
}
