//! A placement name belongs to the original monster slot, including after
//! an escort crosses into another zone or the original body revives.
use super::{ranch, CommunityCatalog, Goal, World};
use crate::Monster;
use anyhow::{ensure, Result};
use std::{collections::BTreeSet, sync::Arc};

impl CommunityCatalog {
    /// Enable named actors only for the selected job and its follow-ups.
    /// Old campaigns retain their unnamed placements and rule fingerprints.
    pub fn with_mission_identities(mut self, selected: Option<&str>) -> Result<Self> {
        let mut current = selected.map(str::to_owned);
        let mut seen = BTreeSet::new();
        while let Some(id) = current.filter(|id| seen.insert(id.clone())) {
            let Some(step) = Arc::make_mut(&mut self.0).missions.get_mut(&id) else {
                break;
            };
            current = step.followup.clone();
            if id == ranch::JOB {
                step.mission_identities = true;
            }
            let Goal::Assignment(task) = &step.goal else {
                continue;
            };
            for name in task
                .updates
                .iter()
                .flat_map(|layer| layer["place_monster"].as_array().into_iter().flatten())
                .filter_map(|row| row.get("name"))
            {
                if matches!(name.as_str(), Some("" | "NONE")) {
                    continue;
                }
                ensure!(
                    name.as_str()
                        .is_some_and(|s| !s.trim().is_empty() && !s.contains(char::is_control)),
                    "invalid mission monster name"
                );
                step.mission_identities = true;
            }
        }
        Ok(self)
    }
}

impl World<'_> {
    /// Resolve an active monster against its regenerated source map.
    pub fn mission_monster_name<'m>(&'m self, monster: &'m Monster<'_>) -> Option<&'m str> {
        if let Some(name) = monster.native.as_ref().and_then(|m| m.name.as_deref()) {
            return Some(name);
        }
        if let Some(name) = self.city_monster_name(monster) {
            return Some(name);
        }
        let (zone, slot) = self.monster_origin(monster);
        if let Some(name) = self.horde_leader_name(zone, slot) {
            return Some(name);
        }
        self.zone_map(zone)?
            .assignment
            .as_ref()?
            .names
            .get(&slot)
            .map(String::as_str)
    }
}
