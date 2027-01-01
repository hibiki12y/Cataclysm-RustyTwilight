//! Wildcard auto-pickup rules (`src/auto_pickup.cpp`).
//!
//! Stored in the `features` world table under `gates::UI_PICKUP_RULES` and
//! omitted when empty. A new manual start requires both the option and an
//! include rule. Legacy automatic starts retain their unfiltered fallback.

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
    /// Global defaults come first so character exceptions always run last.
    /// Saves from before the two tabs contain only character rules.
    #[serde(default, skip_serializing_if = "is_zero")]
    global_count: usize,
    /// When set, automatic pickup on movement checks carry weight and volume.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub limit_capacity: bool,
    /// Only store an override of the immutable starting option. Changing this
    /// never changes the capacity or dangerous-pickup rules of the survivor.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub toggle_auto_pickup: bool,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

impl Rules {
    fn is_empty(&self) -> bool {
        self.rules.is_empty() && !self.limit_capacity && !self.toggle_auto_pickup
    }

    fn validate_entries(&self) -> Result<()> {
        ensure!(self.rules.len() <= MAX_RULES, "too many pickup rules");
        ensure!(
            self.global_count <= self.rules.len(),
            "invalid global pickup rule count"
        );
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
        ensure!(!self.is_empty(), "empty pickup rules");
        self.validate_entries()
    }
}

/// Case-insensitive wildcard matcher supporting `*` and `?` (BN `test_pattern`).
pub fn matches_pattern(pattern: &str, text: &str) -> bool {
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut match_at = 0usize;
    while ti < text.len() {
        let p_ch = pattern[pi..].chars().next();
        let t_ch = text[ti..].chars().next().expect("valid char boundary");
        if let Some(p) = p_ch {
            if p == '?' || p.eq_ignore_ascii_case(&t_ch) {
                pi += p.len_utf8();
                ti += t_ch.len_utf8();
                continue;
            }
            if p == '*' {
                star = Some(pi);
                match_at = ti;
                pi += p.len_utf8();
                continue;
            }
        }
        if let Some(s) = star {
            pi = s + 1; // '*' is 1 UTF-8 byte
            let skip = text[match_at..]
                .chars()
                .next()
                .expect("valid char boundary");
            match_at += skip.len_utf8();
            ti = match_at;
        } else {
            return false;
        }
    }
    pattern[pi..].bytes().all(|b| b == b'*')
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

    /// Length of the global prefix in [`Self::pickup_rules`].
    pub fn global_pickup_rule_count(&self) -> usize {
        self.features
            .pickup_rules
            .as_deref()
            .map_or(0, |r| r.global_count)
    }

    /// Whether automatic pickup on movement enforces carry weight and volume.
    pub fn pickup_limit_capacity(&self) -> bool {
        self.in_wave(gates::UI_PICKUP_RULES)
            && self
                .features
                .pickup_rules
                .as_deref()
                .is_some_and(|r| r.limit_capacity)
    }

    /// The option is separate from the initial pickup and carry policy. This
    /// keeps existing saves and replays identical until the player toggles it.
    pub fn auto_pickup_enabled(&self) -> bool {
        let toggled = self.in_wave(gates::UI_PICKUP_RULES)
            && self
                .features
                .pickup_rules
                .as_deref()
                .is_some_and(|r| r.toggle_auto_pickup);
        self.manual_pickup == toggled
    }

    /// Change the walking option without touching the active rule list.
    pub fn set_auto_pickup_enabled(&mut self, enabled: bool) -> Result<()> {
        let toggled = enabled == self.manual_pickup;
        self.update_pickup_rules(|settings| settings.toggle_auto_pickup = toggled)
    }

    /// Enable or disable weight/volume checks during automatic pickup on movement.
    pub fn set_pickup_limit_capacity(&mut self, limit_capacity: bool) -> Result<()> {
        self.update_pickup_rules(|settings| settings.limit_capacity = limit_capacity)
    }

    /// Replace rules without changing the boundary between the two scopes.
    pub fn set_pickup_rules(&mut self, rules: Vec<PickupRule>) -> Result<()> {
        self.update_pickup_rules(|settings| settings.rules = rules)
    }

    fn update_pickup_rules(&mut self, update: impl FnOnce(&mut Rules)) -> Result<()> {
        ensure!(
            self.in_wave(gates::UI_PICKUP_RULES),
            "pickup rules require the rules of the current wave"
        );
        let mut next = self
            .features
            .pickup_rules
            .as_deref()
            .cloned()
            .unwrap_or_default();
        update(&mut next);
        next.validate_entries()?;
        self.features.pickup_rules = (!next.is_empty()).then(|| Box::new(next));
        Ok(())
    }

    /// Append one character rule.
    pub fn add_pickup_rule(&mut self, rule: PickupRule) -> Result<()> {
        self.update_pickup_rules(|settings| settings.rules.push(rule))
    }

    /// Append a global default before the first character rule.
    pub fn add_global_pickup_rule(&mut self, rule: PickupRule) -> Result<()> {
        self.update_pickup_rules(|settings| {
            settings.rules.insert(settings.global_count, rule);
            settings.global_count += 1;
        })
    }

    /// Move a rule to the end of the other scope, keeping its policy and state.
    pub fn move_pickup_rule(&mut self, index: usize) -> Result<()> {
        ensure!(
            index < self.pickup_rules().len(),
            "pickup rule index out of bounds"
        );
        self.update_pickup_rules(|settings| {
            let rule = settings.rules.remove(index);
            if index < settings.global_count {
                settings.global_count -= 1;
                settings.rules.push(rule);
            } else {
                settings.rules.insert(settings.global_count, rule);
                settings.global_count += 1;
            }
        })
    }

    /// Remove the rule at `index`.
    pub fn remove_pickup_rule(&mut self, index: usize) -> Result<()> {
        ensure!(
            index < self.pickup_rules().len(),
            "pickup rule index out of bounds"
        );
        self.update_pickup_rules(|settings| {
            settings.rules.remove(index);
            if index < settings.global_count {
                settings.global_count -= 1;
            }
        })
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

    /// Preview a pattern in the rule manager with the same id and name as
    /// automatic collection. The display language does not affect matching.
    pub fn pickup_rule_matches(&self, pattern: &str, kind: Item) -> bool {
        let id = self.item_id(kind);
        let name = self.item_definition(kind).map_or(id, |d| d.name.as_str());
        matches_pattern(pattern, id) || matches_pattern(pattern, name)
    }

    /// A newly enabled manual start needs an explicit match. Only legacy
    /// automatic starts take everything when the list has no enabled rules.
    pub(in crate::world) fn auto_pickup_allows(&self, kind: Item) -> bool {
        let rules = self.pickup_rules();
        if !rules.iter().any(|r| r.enabled) {
            return !self.manual_pickup;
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

    /// What: zero-alloc byte-cursor `matches_pattern` matches the legacy
    /// `Vec<char>` implementation across ASCII case-folding, `*`/`?`
    /// backtracking, trailing stars, empty strings, and UTF-8 (Korean) input.
    /// Why: `[SAFE-9]` replaces per-call allocations without changing any match.
    /// How: compare `matches_pattern` against the reference helper on edge cases.
    #[test]
    fn matches_pattern_matches_legacy_utf8_and_backtracking() {
        fn reference(pattern: &str, text: &str) -> bool {
            let pat: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
            let txt: Vec<char> = text.to_ascii_lowercase().chars().collect();
            let (mut pi, mut ti) = (0usize, 0usize);
            let mut star: Option<usize> = None;
            let mut match_at = 0usize;
            while ti < txt.len() {
                if pi < pat.len() && (pat[pi] == '?' || pat[pi] == txt[ti]) {
                    pi += 1;
                    ti += 1;
                } else if pi < pat.len() && pat[pi] == '*' {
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
            while pi < pat.len() && pat[pi] == '*' {
                pi += 1;
            }
            pi == pat.len()
        }

        let patterns = [
            "",
            "*",
            "***",
            "?",
            "a*b*c",
            "AMMO_*",
            "*knife?",
            "a*b***",
            "*배터리?",
            "방탄*조끼",
            "물병?",
            "*가*나*다",
        ];
        let texts = [
            "",
            "a",
            "abc",
            "axxxbxxxc",
            "axxxbxxx",
            "ammo_9MM",
            "Ammo_",
            "combat_knife1",
            "combat_knife12",
            "ab",
            "중형배터리1",
            "중형배터리12",
            "배터리A",
            "방탄조끼",
            "방탄 경량 조끼",
            "물병A",
            "물병",
            "가나다",
            "가12나34다",
            "가12나34",
        ];
        for pat in patterns {
            for txt in texts {
                assert_eq!(
                    matches_pattern(pat, txt),
                    reference(pat, txt),
                    "mismatch for pattern={pat:?} text={txt:?}"
                );
            }
        }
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

    /// A manual start takes nothing until explicitly enabled with a rule.
    /// Save each option change and check that the original carry policy and
    /// options survive both a reload and deleting the last pattern.
    #[test]
    fn walking_option_is_independent_of_start_and_capacity() {
        let mut w = yard(Some(Wave::CURRENT));
        w.set_manual_pickup(true);
        w.set_pickup_limit_capacity(true).unwrap();
        let rag = data().item_kind("rag").unwrap();
        let at = Point { x: 1, y: 0 };
        w.place_item(at, rag, 1).unwrap();
        assert!(!w.auto_pickup_enabled());
        w.set_auto_pickup_enabled(true).unwrap();
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(w.count(rag), 0);
        w.add_pickup_rule(PickupRule {
            pattern: "RA?".into(),
            enabled: true,
            ..Default::default()
        })
        .unwrap();
        assert!(w.pickup_rule_matches("RA?", rag));
        let saved = w.snapshot().unwrap();
        let mut back = yard(Some(Wave::CURRENT));
        back.set_manual_pickup(true);
        back.set_pickup_limit_capacity(true).unwrap();
        back.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        assert!(back.manual_pickup());
        assert!(back.auto_pickup_enabled());
        assert!(back.pickup_limit_capacity());
        assert_eq!(back.apply(Action::Step(Direction::West)), Outcome::Moved);
        assert_eq!(back.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(back.count(rag), 1);
        back.remove_pickup_rule(0).unwrap();
        assert!(back.auto_pickup_enabled());
        back.set_auto_pickup_enabled(false).unwrap();
        assert!(!back.auto_pickup_enabled());
        assert!(back.pickup_limit_capacity());
        assert_eq!(
            serde_json::to_value(back.snapshot().unwrap()).unwrap()["features"]["pickup_rules"],
            json!({"limit_capacity": true})
        );
    }

    /// Older automatic starts still take unfiltered items. Turning pickup off
    /// and back on returns to the old serialized form without extra settings.
    #[test]
    fn legacy_automatic_starts_keep_their_unfiltered_default() {
        let mut w = yard(Some(Wave::CURRENT));
        let rag = data().item_kind("rag").unwrap();
        w.place_item(Point { x: 1, y: 0 }, rag, 1).unwrap();
        assert!(w.auto_pickup_enabled());
        w.set_auto_pickup_enabled(false).unwrap();
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(w.count(rag), 0);
        w.set_auto_pickup_enabled(true).unwrap();
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(w.count(rag), 1);
        let save = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(save["features"].get("pickup_rules").is_none());
        assert!(yard(None).set_auto_pickup_enabled(false).is_err());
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

    /// A saved global prefix cannot run past the list. Move a character rule
    /// into the prefix, reload, reject a forged count, then remove the prefix.
    #[test]
    fn global_pickup_rules_are_bounded_and_legacy_lists_are_character_only() {
        let mut world = yard(Some(Wave::CURRENT));
        world
            .add_pickup_rule(PickupRule {
                pattern: "rag".into(),
                enabled: true,
                exclude: true,
            })
            .unwrap();
        let legacy = serde_json::to_value(world.snapshot().unwrap()).unwrap();
        assert!(legacy["features"]["pickup_rules"]
            .get("global_count")
            .is_none());
        let mut loaded = yard(Some(Wave::CURRENT));
        loaded
            .restore_snapshot(&serde_json::from_value(legacy).unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(loaded.global_pickup_rule_count(), 0);
        loaded.move_pickup_rule(0).unwrap();
        let saved = loaded.snapshot().unwrap();
        let mut resumed = yard(Some(Wave::CURRENT));
        resumed
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap();
        assert_eq!(resumed.global_pickup_rule_count(), 1);
        assert_eq!(resumed.pickup_rules(), world.pickup_rules());
        let mut bad = serde_json::to_value(saved).unwrap();
        bad["features"]["pickup_rules"]["global_count"] = json!(2);
        let mut copy = yard(Some(Wave::CURRENT));
        let error = copy
            .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
            .unwrap_err();
        assert!(format!("{error:#}").contains("invalid global pickup rule count"));
        resumed.remove_pickup_rule(0).unwrap();
        assert_eq!(resumed.global_pickup_rule_count(), 0);
        let saved = serde_json::to_value(resumed.snapshot().unwrap()).unwrap();
        assert!(saved["features"].get("pickup_rules").is_none());
    }

    /// What: `limit_capacity` prevents automatic pickup from exceeding carry
    /// volume/weight, flags `last_pickup_blocked`, persists across snapshots,
    /// and is omitted when false. Why: fresh `--campaign` runs vacuumed 20 L
    /// into 0–1 L capacity without changing legacy unlimited-inventory tests.
    /// How: enable `limit_capacity`, step onto a heavy/bulky rock with a naked
    /// survivor, verify it stays on the floor, and round-trip the snapshot.
    #[test]
    fn limit_capacity_leaves_excess_items_and_round_trips() {
        let mut w = yard(Some(Wave::CURRENT));
        w.set_survivor(crate::Survivor::new(data())).unwrap();
        w.set_pickup_limit_capacity(true).unwrap();
        let rock = data().item_kind("rock").unwrap();
        w.place_item(Point { x: 1, y: 0 }, rock, 1).unwrap();
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(w.count(rock), 0);
        assert!(w.last_pickup_blocked());
        assert_eq!(w.items_at(Point { x: 1, y: 0 }), &[(rock, 1)]);

        let saved = w.snapshot().unwrap();
        let mut back = yard(Some(Wave::CURRENT));
        back.set_survivor(crate::Survivor::new(data())).unwrap();
        back.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        assert!(back.pickup_limit_capacity());

        let mut old_json = serde_json::to_value(&saved).unwrap();
        old_json["wave"] = json!(2);
        let mut old = yard(Some(Wave::CURRENT));
        old.set_survivor(crate::Survivor::new(data())).unwrap();
        assert!(old
            .restore_snapshot(&serde_json::from_value(old_json).unwrap(), |_| {
                unreachable!()
            })
            .is_err());

        w.set_pickup_limit_capacity(false).unwrap();
        let cleared = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(cleared["features"].get("pickup_rules").is_none());
    }
}
