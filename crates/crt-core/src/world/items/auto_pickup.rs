//! Wildcard auto-pickup rules (`src/auto_pickup.cpp`).
//!
//! Stored in the `features` world table under `gates::UI_PICKUP_RULES` and
//! omitted when empty. When no enabled rules exist, walking collects every
//! accessible item as before; `--manual-pickup` always stays in control.

use super::{super::World, Item};
use crate::world::{features::subsystem::Subsystem, gates};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

/// Maximum number of saved pickup rules.
pub const MAX_RULES: usize = 256;
/// Maximum byte length of a single wildcard pattern.
pub const MAX_PATTERN_BYTES: usize = 128;

/// One wildcard include or exclude rule evaluated in list order (last match wins).
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PickupRule {
    pub pattern: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exclude: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub enabled: bool,
}

/// World-table state for auto-pickup rules.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<PickupRule>,
}

impl Rules {
    fn validate_entries(&self) -> Result<()> {
        ensure!(self.rules.len() <= MAX_RULES, "too many pickup rules");
        for rule in &self.rules {
            ensure!(
                !rule.pattern.is_empty()
                    && rule.pattern.len() <= MAX_PATTERN_BYTES
                    && !rule.pattern.chars().any(char::is_control),
                "invalid pickup rule pattern"
            );
        }
        Ok(())
    }
}

impl Subsystem for Rules {
    fn wave() -> u16 {
        gates::UI_PICKUP_RULES
    }

    fn validate(&self, _world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(!self.rules.is_empty(), "empty pickup rules");
        self.validate_entries()
    }
}

/// Case-insensitive wildcard matcher supporting `*` and `?` (BN `test_pattern`).
pub fn matches_pattern(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let t: Vec<char> = text.to_ascii_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut match_at = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            match_at = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            match_at += 1;
            ti = match_at;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Evaluate enabled rules in order; the last matching rule wins.
/// Returns `None` when no enabled rule matches.
pub fn evaluate_rules(rules: &[PickupRule], id: &str, name: &str) -> Option<bool> {
    let mut decision = None;
    for rule in rules {
        if !rule.enabled {
            continue;
        }
        if matches_pattern(&rule.pattern, id) || matches_pattern(&rule.pattern, name) {
            decision = Some(!rule.exclude);
        }
    }
    decision
}

impl World<'_> {
    /// Current saved auto-pickup rules (empty when unset or on earlier waves).
    pub fn pickup_rules(&self) -> &[PickupRule] {
        if !self.in_wave(gates::UI_PICKUP_RULES) {
            return &[];
        }
        self.features
            .pickup_rules
            .as_deref()
            .map_or(&[], |r| r.rules.as_slice())
    }

    /// Replace the auto-pickup rule list (omitted from the save when empty).
    pub fn set_pickup_rules(&mut self, rules: Vec<PickupRule>) -> Result<()> {
        ensure!(
            self.in_wave(gates::UI_PICKUP_RULES),
            "pickup rules require the rules of the current wave"
        );
        let next = Rules { rules };
        next.validate_entries()?;
        self.features.pickup_rules = if next.rules.is_empty() {
            None
        } else {
            Some(Box::new(next))
        };
        Ok(())
    }

    /// Append one rule.
    pub fn add_pickup_rule(&mut self, rule: PickupRule) -> Result<()> {
        let mut rules = self.pickup_rules().to_vec();
        rules.push(rule);
        self.set_pickup_rules(rules)
    }

    /// Remove the rule at `index`.
    pub fn remove_pickup_rule(&mut self, index: usize) -> Result<()> {
        let mut rules = self.pickup_rules().to_vec();
        ensure!(index < rules.len(), "pickup rule index out of bounds");
        rules.remove(index);
        self.set_pickup_rules(rules)
    }

    /// Toggle whether the rule at `index` is enabled.
    pub fn toggle_pickup_rule(&mut self, index: usize) -> Result<()> {
        let mut rules = self.pickup_rules().to_vec();
        let rule = rules
            .get_mut(index)
            .ok_or_else(|| anyhow::anyhow!("pickup rule index out of bounds"))?;
        rule.enabled = !rule.enabled;
        self.set_pickup_rules(rules)
    }

    /// Whether walking may auto-pickup `kind`. Returns `true` when no enabled
    /// rules exist or before `gates::UI_PICKUP_RULES`.
    pub(in crate::world) fn auto_pickup_allows(&self, kind: Item) -> bool {
        let rules = self.pickup_rules();
        if !rules.iter().any(|r| r.enabled) {
            return true;
        }
        let id = self.item_id(kind);
        let name = self.item_definition(kind).map_or(id, |d| d.name.as_str());
        matches!(evaluate_rules(rules, id, name), Some(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Catalog, Direction, MapSpec, Outcome, Point, Wave};
    use serde_json::json;
    use std::{path::Path, sync::OnceLock};

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
        })
    }

    fn yard(wave: Option<Wave>) -> World<'static> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": ["....."], "fill_ter": "t_floor"})).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w
    }

    /// What: wildcard `*`/`?` matching and last-matching-rule-wins evaluation.
    /// Why: BN evaluates auto-pickup rules in order so later excludes override earlier includes.
    /// How: test exact, prefix, suffix, `?`, case insensitivity, and disabled rules.
    #[test]
    fn wildcard_rules_follow_last_match_wins() {
        assert!(matches_pattern("ammo_*", "ammo_9mm"));
        assert!(matches_pattern("*knife?", "knife1"));
        assert!(!matches_pattern("*knife?", "knife12"));
        assert!(matches_pattern("RAG", "rag"));

        let rules = vec![
            PickupRule {
                pattern: "*".into(),
                exclude: false,
                enabled: true,
            },
            PickupRule {
                pattern: "rock".into(),
                exclude: true,
                enabled: true,
            },
            PickupRule {
                pattern: "rock".into(),
                exclude: false,
                enabled: false,
            },
        ];
        assert_eq!(evaluate_rules(&rules, "rag", "rag"), Some(true));
        assert_eq!(evaluate_rules(&rules, "rock", "rock"), Some(false));
        assert_eq!(evaluate_rules(&[], "rock", "rock"), None);
    }

    /// What: walking collects only items matching enabled pickup rules, while
    /// `--manual-pickup` stays completely unchanged.
    /// Why: auto-pickup filtering must gate `take_at` without breaking manual pickup.
    /// How: place `rag` and `rock` on `(1, 0)`, enable include-`rag` rule, step east.
    #[test]
    fn walking_collects_only_matching_items_and_respects_manual_pickup() {
        let mut w = yard(Some(Wave::CURRENT));
        let rag = data().item_kind("rag").unwrap();
        let rock = data().item_kind("rock").unwrap();
        w.place_item(Point { x: 1, y: 0 }, rag, 1).unwrap();
        w.place_item(Point { x: 1, y: 0 }, rock, 1).unwrap();
        w.add_pickup_rule(PickupRule {
            pattern: "rag".into(),
            exclude: false,
            enabled: true,
        })
        .unwrap();
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(w.count(rag), 1);
        assert_eq!(w.count(rock), 0);

        let mut manual = yard(Some(Wave::CURRENT));
        manual.set_manual_pickup(true);
        manual.place_item(Point { x: 1, y: 0 }, rag, 1).unwrap();
        manual
            .add_pickup_rule(PickupRule {
                pattern: "*".into(),
                exclude: false,
                enabled: true,
            })
            .unwrap();
        assert_eq!(manual.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(manual.count(rag), 0);
    }

    /// What: pickup rules persist across snapshots, omit when empty, and reject earlier waves.
    /// Why: saved state must be empty when unused and cannot leak into released saves.
    /// How: check fresh save omits `pickup_rules`, round-trip non-empty rules, rewind wave to 2.
    #[test]
    fn pickup_rules_round_trip_omit_empty_and_gate_wave() {
        let mut w = yard(Some(Wave::CURRENT));
        let empty = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(empty["features"].get("pickup_rules").is_none());

        w.add_pickup_rule(PickupRule {
            pattern: "ammo_*".into(),
            exclude: false,
            enabled: true,
        })
        .unwrap();
        let saved = w.snapshot().unwrap();
        let mut reloaded = yard(Some(Wave::CURRENT));
        reloaded
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap();
        assert_eq!(reloaded.pickup_rules(), w.pickup_rules());

        let mut old_json = serde_json::to_value(&saved).unwrap();
        old_json["wave"] = json!(2);
        let old_snap = serde_json::from_value(old_json).unwrap();
        let mut old = yard(Some(Wave::CURRENT));
        assert!(old.restore_snapshot(&old_snap, |_| unreachable!()).is_err());

        // Tampered empty `rules: []` and control-char patterns must be rejected.
        for bad in [
            json!({"rules": []}),
            json!({"rules": [{"pattern": "ammo\n*", "enabled": true}]}),
        ] {
            let mut tampered = serde_json::to_value(&saved).unwrap();
            tampered["features"]["pickup_rules"] = bad;
            let snap = serde_json::from_value(tampered).unwrap();
            let mut check = yard(Some(Wave::CURRENT));
            assert!(check.restore_snapshot(&snap, |_| unreachable!()).is_err());
        }

        w.remove_pickup_rule(0).unwrap();
        assert!(w.pickup_rules().is_empty());
        let cleared = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(cleared["features"].get("pickup_rules").is_none());
    }
}
