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
            .filter(|u| self.has_bionic(u))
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
    /// differs from its shipped BN default (`h_coeff = 1.0`, `mob_penalty = 0.0`,
    /// `range_mult = 1.0`), keeping unmodified games byte-for-byte identical.
    pub(in crate::world) fn pathfinding_tuning(&self) -> Option<PathfindingTuning> {
        if !self.option_effects_enabled() {
            return None;
        }
        let opts = self.map.catalog().options();
        let h_coeff = opts
            .number("PATHFINDING_H_COEFF_DEFAULT")
            .unwrap_or(1.0)
            .max(0.0);
        let mob_penalty = opts
            .number("PATHFINDING_MOB_PRESENCE_PENALTY_DEFAULT")
            .unwrap_or(0.0)
            .max(0.0);
        let range_mult = opts
            .number("PATHFINDING_RANGE_MULT")
            .unwrap_or(1.0)
            .clamp(0.25, 2.0);
        if (h_coeff - 1.0).abs() < f64::EPSILON
            && mob_penalty.abs() < f64::EPSILON
            && (range_mult - 1.0).abs() < f64::EPSILON
        {
            return None;
        }
        Some(PathfindingTuning {
            h_coeff,
            mob_penalty,
            range_mult,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, Cell, Map, Point, Survivor, Wave};

    fn floor_world(wave: Wave) -> World<'static> {
        let data = data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data, 12, 8, vec![floor; 96]);
        let mut w = World::new(map, Point { x: 1, y: 3 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w
    }

    /// What: shipped `data/json/pathfinding_options.json` defaults must NOT
    /// activate `pursuit_step_tuned`.
    /// Why: unmodified games must keep the exact existing Dijkstra pursuit.
    /// How: load the real shipped catalog and assert `pathfinding_tuning().is_none()`.
    #[test]
    fn shipped_pathfinding_defaults_keep_original_pursuit() {
        let w = floor_world(Wave::CURRENT);
        assert_eq!(w.pathfinding_tuning(), None);
    }

    /// What: `pursuit_step_tuned` steers around crowds without billing the
    /// crowd penalty as real movement time.
    /// Why: callers subtract the returned cost from the monster's move credit.
    /// How: place a bystander beside the direct path and assert the returned
    /// step cost equals `monster_step_cost` (terrain cost only).
    #[test]
    fn tuned_pursuit_returns_real_step_cost_not_crowd_penalty() {
        let mut w = floor_world(Wave::CURRENT);
        let tuning = PathfindingTuning {
            h_coeff: 1.0,
            mob_penalty: 4.0,
            range_mult: 1.0,
        };
        w.spawn_enemy(Point { x: 6, y: 3 }, crate::ZombieKind::Basic)
            .unwrap();
        w.spawn_enemy(Point { x: 4, y: 3 }, crate::ZombieKind::Basic)
            .unwrap();
        let chaser = w.zombies[0].clone();
        let (next, cost) = w
            .pursuit_step_tuned(&chaser, Point { x: 1, y: 3 }, tuning)
            .unwrap();
        let terrain = w.monster_step_cost(&chaser, chaser.position, next).unwrap();
        assert_eq!(cost, terrain);
    }
}
