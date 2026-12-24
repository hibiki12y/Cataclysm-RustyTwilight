//! Gameplay effects of BN `EXTERNAL_OPTION` mod settings (`L05:effects`).
//! Strictly gated on `gates::LUA_OPTION_EFFECTS` so worlds without the wave
//! or without those mod options keep their exact existing behavior.

use std::collections::BTreeMap;

use super::{gates, World};

/// Optional overrides from `pathfinding_stockfish` (`PATHFINDING_*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::world) struct PathfindingTuning {
    pub h_coeff: f64,
    pub mob_penalty: f64,
    pub range_mult: f64,
}

impl World<'_> {
    /// Whether mod option effects are enabled by wave rules.
    pub fn option_effects_enabled(&self) -> bool {
        self.in_wave(gates::LUA_OPTION_EFFECTS)
    }

    /// BN `CBM_SLOTS_ENABLED`: enforce per-body-part bionic slot limits.
    pub fn cbm_slots_enabled(&self) -> bool {
        self.option_effects_enabled()
            && self.map.catalog().options().bool("CBM_SLOTS_ENABLED") == Some(true)
    }

    /// BN `Character::bionic_installation_issues`: returns `true` if installing
    /// `id` fits inside every occupied body part's free slots (accounting for
    /// slots freed by replacing `upgraded_bionic`). Always `true` unless
    /// `CBM_SLOTS_ENABLED` is active.
    pub fn cbm_slots_fit(&self, id: &str) -> bool {
        if !self.cbm_slots_enabled() {
            return true;
        }
        let data = self.map.catalog();
        let Some(target) = data.bionic(id) else {
            return true;
        };
        let mut used = BTreeMap::<&str, u16>::new();
        for (installed, _) in self.installed_bionics() {
            for (part, count) in &installed.occupied_bodyparts {
                let entry = used.entry(part.as_str()).or_default();
                *entry = entry.saturating_add(*count);
            }
        }
        let upgraded = target
            .upgraded_bionic
            .as_deref()
            .and_then(|u| data.bionic(u));
        for (part, need) in &target.occupied_bodyparts {
            let total = data.bionic_slots(part);
            let occupied = used.get(part.as_str()).copied().unwrap_or(0);
            let free = total.saturating_sub(occupied);
            let freed = upgraded
                .and_then(|u| {
                    u.occupied_bodyparts
                        .iter()
                        .find(|(p, _)| p == part)
                        .map(|(_, n)| *n)
                })
                .unwrap_or(0);
            let lacked = i32::from(*need) - i32::from(free) - i32::from(freed);
            if lacked > 0 {
                return false;
            }
        }
        true
    }

    /// BN `MANUAL_BIONIC_INSTALLATION`: when explicitly set to `false`, refuse
    /// self-installation without `DEBUG_BIONICS`.
    pub(in crate::world) fn manual_bionic_install_allowed(&self) -> bool {
        if !self.option_effects_enabled() {
            return true;
        }
        self.map
            .catalog()
            .options()
            .bool("MANUAL_BIONIC_INSTALLATION")
            != Some(false)
            || self.has_mutation("DEBUG_BIONICS")
    }

    /// BN `BALANCED_MUTATIONS`: when explicitly set to `false` (as in the
    /// `Old_Mutations` mod), `mutate` may force a negative-point trait (1 in 3).
    pub(in crate::world) fn unbalanced_mutations_enabled(&self) -> bool {
        self.option_effects_enabled()
            && self.map.catalog().options().bool("BALANCED_MUTATIONS") == Some(false)
    }

    /// Returns `Some` only when at least one supported `PATHFINDING_*` option
    /// is present, keeping default pursuit byte-for-byte identical.
    pub(in crate::world) fn pathfinding_tuning(&self) -> Option<PathfindingTuning> {
        if !self.option_effects_enabled() {
            return None;
        }
        let opts = self.map.catalog().options();
        let h_coeff = opts.number("PATHFINDING_H_COEFF_DEFAULT");
        let mob_penalty = opts.number("PATHFINDING_MOB_PRESENCE_PENALTY_DEFAULT");
        let range_mult = opts.number("PATHFINDING_RANGE_MULT");
        if h_coeff.is_none() && mob_penalty.is_none() && range_mult.is_none() {
            return None;
        }
        Some(PathfindingTuning {
            h_coeff: h_coeff.unwrap_or(0.0).max(0.0),
            mob_penalty: mob_penalty.unwrap_or(0.0).max(0.0),
            range_mult: range_mult.unwrap_or(1.0).clamp(0.25, 2.0),
        })
    }
}
