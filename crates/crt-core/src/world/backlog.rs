//! Suspended activity queue (`Character::backlog` in BN) and BN import
//! helpers for queued survivor activities, resident activities, and
//! `ACT_HACKSAW` / `ACT_BOLTCUTTING` / `ACT_OXYTORCH` / `ACT_MOVE_LOOT`.

use std::collections::BTreeSet;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{gates, World};
use crate::{Catalog, Point};

/// Hard upper bound on queued activities to keep checkpoints bounded.
pub(crate) const MAX_BACKLOG: usize = 128;

/// BN activities that can never be resumed and must restart from scratch when
/// assigned again (exact 50 entries from `data/json/player_activities.json`
/// with `"no_resume": true`).
const NO_RESUME: &[&str] = &[
    "ACT_ADV_INVENTORY",
    "ACT_AIM",
    "ACT_ARMOR_LAYERS",
    "ACT_ASSIST",
    "ACT_ATM",
    "ACT_AUTODRIVE",
    "ACT_CHOP_PLANKS",
    "ACT_CONSUME_DRINK_MENU",
    "ACT_CONSUME_FOOD_MENU",
    "ACT_CONSUME_MEDS_MENU",
    "ACT_DROP",
    "ACT_EAT_MENU",
    "ACT_ENCHANT",
    "ACT_FERTILIZE_PLOT",
    "ACT_FETCH_REQUIRED",
    "ACT_FILL_LIQUID",
    "ACT_FIND_MOUNT",
    "ACT_HACKING",
    "ACT_LOCKPICK",
    "ACT_LONGSALVAGE",
    "ACT_MIGRATION_CANCEL",
    "ACT_MILK",
    "ACT_MIND_SPLICER",
    "ACT_MOVE_ITEMS",
    "ACT_MULTIPLE_BUTCHER",
    "ACT_MULTIPLE_CHOP_PLANKS",
    "ACT_MULTIPLE_CHOP_TREES",
    "ACT_MULTIPLE_CONSTRUCTION",
    "ACT_MULTIPLE_DISSECT",
    "ACT_MULTIPLE_FARM",
    "ACT_MULTIPLE_MINE",
    "ACT_PICKUP",
    "ACT_PULP",
    "ACT_ROBOT_CONTROL",
    "ACT_SHEAR",
    "ACT_SPELLCASTING",
    "ACT_START_FIRE",
    "ACT_STASH",
    "ACT_STUDY_SPELL",
    "ACT_THROW",
    "ACT_TRAVELLING",
    "ACT_TREE_COMMUNION",
    "ACT_VEHICLE_DECONSTRUCTION",
    "ACT_VEHICLE_REPAIR",
    "ACT_WAIT",
    "ACT_WAIT_NPC",
    "ACT_WAIT_STAMINA",
    "ACT_WAIT_WEATHER",
    "ACT_WASH_SELF",
    "ACT_WEAR",
];

/// Tool-cutting and loot-sorting activities carried by `npc-backlog`.
const TOOL_AND_LOOT: &[&str] = &[
    "ACT_HACKSAW",
    "ACT_BOLTCUTTING",
    "ACT_OXYTORCH",
    "ACT_MOVE_LOOT",
];

/// One suspended activity entry ordered front-to-back (`entries[0]` is the
/// most recently interrupted activity, matching BN's `Character::backlog`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BacklogEntry {
    /// BN activity type id (e.g. `"ACT_READ"`, `"ACT_TRAIN"`, `"ACT_HACKSAW"`).
    pub activity_id: String,
    /// Optional target label (book id, skill/spell subject, blueprint id, etc.).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
    /// Original total moves (`moves_total`).
    pub total_moves: u32,
    /// Remaining moves (`moves_left`).
    pub remaining_moves: u32,
    /// When `true`, re-assigning restarts from scratch instead of resuming.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_resume: bool,
    /// Optional integer index (e.g. teacher id for `ACT_TRAIN`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<i32>,
    /// Optional local tile position for terrain or zone activities.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Point>,
    /// Resident BN id when imported from `npcs[].activity` or `npcs[].backlog`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resident: Option<i32>,
}

impl BacklogEntry {
    /// Returns whether this entry matches `(activity_id, target)`.
    pub fn matches(&self, activity_id: &str, target: &str) -> bool {
        self.activity_id == activity_id && self.target == target
    }

    /// Structural validity check for checkpoint and import validation.
    pub fn valid(&self) -> bool {
        let plain = |s: &str, max: usize| s.len() <= max && !s.chars().any(char::is_control);
        !self.activity_id.trim().is_empty()
            && plain(&self.activity_id, 128)
            && plain(&self.target, 256)
            && (self.total_moves == 0 || self.remaining_moves <= self.total_moves)
    }
}

/// Ordered backlog of interrupted activities. Omitted from snapshots when empty.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backlog {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<BacklogEntry>,
}

impl Backlog {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Returns `true` for BN activities marked `no_resume`.
pub(in crate::world) fn is_no_resume(activity_id: &str) -> bool {
    NO_RESUME.contains(&activity_id)
}

/// Returns `true` for activities handled directly by `npc-backlog`.
pub(in crate::world) fn is_known_activity(activity_id: &str) -> bool {
    matches!(activity_id, "ACT_READ" | "ACT_TRAIN") || TOOL_AND_LOOT.contains(&activity_id)
}

fn clean_label(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn activity_display_name(id: &str, data: &Catalog) -> String {
    data.activity_verb(id)
        .map(clean_label)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| clean_label(id))
}

fn parse_entry(activity: &Value, resident: Option<i32>) -> Option<BacklogEntry> {
    let id = activity.get("type")?.as_str()?;
    if id == "ACT_NULL" || id == "ACT_MIGRATION_CANCEL" {
        return None;
    }
    let total_moves = activity
        .get("moves_total")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0);
    let remaining_moves = activity
        .get("moves_left")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(total_moves)
        .min(if total_moves == 0 {
            u32::MAX
        } else {
            total_moves
        });
    let target = activity
        .get("name")
        .and_then(Value::as_str)
        .map(clean_label)
        .unwrap_or_default();
    let index = activity
        .get("index")
        .and_then(Value::as_i64)
        .and_then(|n| i32::try_from(n).ok());
    let no_resume = is_no_resume(id)
        || activity
            .get("no_resume")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    let entry = BacklogEntry {
        activity_id: id.to_owned(),
        target,
        total_moves,
        remaining_moves,
        no_resume,
        index,
        position: None,
        resident,
    };
    entry.valid().then_some(entry)
}

/// Import a survivor's `player.backlog` queue in order, warning by name for
/// any activity CRT does not support.
#[allow(dead_code)]
pub(in crate::world) fn read_player_backlog(
    player: &Value,
    data: &Catalog,
    warnings: &mut BTreeSet<String>,
) -> Vec<BacklogEntry> {
    let Some(items) = player.get("backlog").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let Some(entry) = parse_entry(item, None) else {
            continue;
        };
        if !is_known_activity(&entry.activity_id) && !entry.no_resume {
            let name = activity_display_name(&entry.activity_id, data);
            let number = idx + 1;
            warnings.insert(format!(
                "Suspended BN activity {number} was queued without full runtime support: {name}."
            ));
        }
        if entries.len() < MAX_BACKLOG {
            entries.push(entry);
        }
    }
    entries
}

/// Import resident `npcs[].activity` and `npcs[].backlog` queues. Known tasks
/// are preserved with `resident: Some(id)`; unsupported tasks emit a warning
/// naming both the resident and the activity.
#[allow(dead_code)]
pub(in crate::world) fn read_resident_activities(
    residents: &[Value],
    data: &Catalog,
    warnings: &mut BTreeSet<String>,
) -> Vec<BacklogEntry> {
    let mut entries = Vec::new();
    for npc in residents {
        let npc_id = npc
            .get("id")
            .and_then(Value::as_i64)
            .and_then(|n| i32::try_from(n).ok());
        let npc_name = npc
            .get("name")
            .and_then(Value::as_str)
            .map(clean_label)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "resident".into());
        let queued = npc
            .get("backlog")
            .and_then(Value::as_array)
            .into_iter()
            .flatten();
        for activity in npc.get("activity").into_iter().chain(queued) {
            let Some(entry) = parse_entry(activity, npc_id) else {
                continue;
            };
            if is_known_activity(&entry.activity_id) {
                if entries.len() < MAX_BACKLOG {
                    entries.push(entry);
                }
            } else {
                let act_name = activity_display_name(&entry.activity_id, data);
                warnings.insert(format!(
                    "Resident BN activity was omitted for {npc_name}: {act_name}."
                ));
            }
        }
    }
    entries
}

impl World<'_> {
    /// Returns the survivor's queued activities in front-to-back order.
    pub fn backlog(&self) -> &[BacklogEntry] {
        &self.backlog.entries
    }

    /// Push an interrupted activity to the front of the backlog (BN's
    /// `Character::assign_activity` pushes the previous activity to index 0).
    pub fn assign_backlog(&mut self, entry: BacklogEntry) -> Result<()> {
        ensure!(
            self.in_wave(gates::NPC_BACKLOG),
            "activity backlog requires the rules of npc-backlog"
        );
        ensure!(entry.valid(), "invalid backlog entry");
        ensure!(
            self.backlog.entries.len() < MAX_BACKLOG,
            "activity backlog is full"
        );
        self.backlog.entries.insert(0, entry);
        Ok(())
    }

    /// Resume the front backlog entry if it matches `(activity_id, target)`.
    /// `no_resume` entries are discarded and return `None` so the caller
    /// restarts from scratch.
    pub fn resume_backlog(&mut self, activity_id: &str, target: &str) -> Option<BacklogEntry> {
        if !self.in_wave(gates::NPC_BACKLOG) {
            return None;
        }
        let front = self.backlog.entries.first()?;
        if !front.matches(activity_id, target) {
            return None;
        }
        let entry = self.backlog.entries.remove(0);
        (!entry.no_resume && !is_no_resume(&entry.activity_id)).then_some(entry)
    }

    /// Resume the front backlog entry unconditionally (BN's
    /// `Character::resume_backlog_activity`). Drops and returns `None` for
    /// `no_resume` entries.
    pub fn resume_any_backlog(&mut self) -> Option<BacklogEntry> {
        if !self.in_wave(gates::NPC_BACKLOG) || self.backlog.entries.is_empty() {
            return None;
        }
        let entry = self.backlog.entries.remove(0);
        (!entry.no_resume && !is_no_resume(&entry.activity_id)).then_some(entry)
    }

    /// Clear the activity backlog (matching BN's `cancel_activity()`).
    pub fn clear_backlog(&mut self) {
        self.backlog.entries.clear();
    }

    pub(super) fn restore_backlog(&mut self, saved: &Backlog) -> Result<()> {
        if saved.is_empty() {
            self.backlog = Backlog::default();
            return Ok(());
        }
        ensure!(
            self.in_wave(gates::NPC_BACKLOG),
            "activity backlog requires the rules of npc-backlog"
        );
        ensure!(
            saved.entries.len() <= MAX_BACKLOG
                && saved.entries.iter().all(|entry| {
                    entry.valid()
                        && entry.position.map_or(true, |p| {
                            entry.resident.is_some() || self.map.at(p).is_some()
                        })
                }),
            "invalid saved activity backlog"
        );
        self.backlog = saved.clone();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Survivor, Wave};
    use crate::MapSpec;
    use serde_json::json;

    fn test_world(wave: Option<Wave>) -> World<'static> {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...","...","..."],"fill_ter":"t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(data)).unwrap();
        w
    }

    /// Verify wave gating: older campaigns omit backlog and refuse `assign_backlog`.
    #[test]
    fn backlog_respects_wave_gate_and_omits_empty_state() {
        let mut old = test_world(Some(Wave::of_release("0.209.0").unwrap()));
        let entry = BacklogEntry {
            activity_id: "ACT_READ".into(),
            target: "manual_mechanics".into(),
            total_moves: 1000,
            remaining_moves: 600,
            no_resume: false,
            index: None,
            position: None,
            resident: None,
        };
        assert!(old.assign_backlog(entry).is_err());
        let snap = old.snapshot().unwrap();
        let json = serde_json::to_value(&snap).unwrap();
        assert!(json.get("backlog").is_none());
    }

    /// Verify queue ordering, resuming matching front entry, dropping `no_resume`
    /// entries so they restart from scratch, and full snapshot round-trip.
    #[test]
    fn backlog_orders_resumes_drops_no_resume_and_round_trips() {
        let mut w = test_world(Some(Wave::CURRENT));
        let read = BacklogEntry {
            activity_id: "ACT_READ".into(),
            target: "manual_mechanics".into(),
            total_moves: 2000,
            remaining_moves: 1000,
            no_resume: false,
            index: None,
            position: None,
            resident: None,
        };
        let train = BacklogEntry {
            activity_id: "ACT_TRAIN".into(),
            target: "mechanics".into(),
            total_moves: 360000,
            remaining_moves: 354000,
            no_resume: false,
            index: Some(1),
            position: None,
            resident: None,
        };
        let wait = BacklogEntry {
            activity_id: "ACT_WAIT".into(),
            target: String::new(),
            total_moves: 180000,
            remaining_moves: 175500,
            no_resume: true,
            index: None,
            position: None,
            resident: None,
        };
        w.assign_backlog(read.clone()).unwrap();
        w.assign_backlog(train.clone()).unwrap();
        w.assign_backlog(wait).unwrap();
        assert_eq!(w.backlog().len(), 3);
        assert_eq!(w.backlog()[0].activity_id, "ACT_WAIT");
        assert_eq!(w.backlog()[1].activity_id, "ACT_TRAIN");
        assert_eq!(w.backlog()[2].activity_id, "ACT_READ");

        // Snapshot round-trip preserves exact order and fields.
        let snap = w.snapshot().unwrap();
        let mut restored = test_world(Some(Wave::CURRENT));
        restored
            .restore_snapshot(&snap, |_| anyhow::bail!("no zones"))
            .unwrap();
        assert_eq!(restored.backlog(), w.backlog());

        // Non-matching target does not pop the front entry.
        assert!(restored.resume_backlog("ACT_TRAIN", "mechanics").is_none());
        assert_eq!(restored.backlog().len(), 3);

        // `no_resume` front entry is dropped and returns None (restart from scratch).
        assert!(restored.resume_backlog("ACT_WAIT", "").is_none());
        assert_eq!(restored.backlog().len(), 2);

        // Matching front entry resumes with its exact remaining moves.
        let got = restored.resume_backlog("ACT_TRAIN", "mechanics").unwrap();
        assert_eq!(got.remaining_moves, 354000);
        assert_eq!(restored.backlog(), &[read]);
    }

    /// Verify BN JSON import keeps player queue order, preserves known resident
    /// work (`ACT_HACKSAW`, `ACT_BOLTCUTTING`, `ACT_OXYTORCH`, `ACT_MOVE_LOOT`),
    /// and warns by resident and activity name for unsupported resident tasks.
    #[test]
    fn import_helpers_preserve_known_and_warn_unsupported() {
        let data = crate::catalog::checkout::data();
        let mut warnings = BTreeSet::new();
        let player = json!({
            "backlog": [
                { "type": "ACT_HACKSAW", "moves_total": 10000, "moves_left": 4000 },
                { "type": "ACT_MYSTERY_TASK", "moves_total": 500, "moves_left": 200 },
                { "type": "ACT_NULL" }
            ]
        });
        let q = read_player_backlog(&player, data, &mut warnings);
        assert_eq!(q.len(), 2);
        assert_eq!(q[0].activity_id, "ACT_HACKSAW");
        assert_eq!(q[0].remaining_moves, 4000);
        assert!(warnings.iter().any(|w| w.contains("ACT_MYSTERY_TASK")));

        warnings.clear();
        let residents = vec![json!({
            "id": 7,
            "name": "CRT Helper",
            "activity": { "type": "ACT_OXYTORCH", "moves_total": 5000, "moves_left": 1200 },
            "backlog": [
                { "type": "ACT_BOLTCUTTING", "moves_total": 3000, "moves_left": 1500 },
                { "type": "ACT_MOVE_LOOT", "moves_total": 100, "moves_left": 100 },
                { "type": "ACT_UNKNOWN_CHORE", "moves_total": 100, "moves_left": 50 }
            ]
        })];
        let rq = read_resident_activities(&residents, data, &mut warnings);
        assert_eq!(rq.len(), 3);
        assert_eq!(rq[0].resident, Some(7));
        assert_eq!(rq[0].activity_id, "ACT_OXYTORCH");
        assert_eq!(rq[1].activity_id, "ACT_BOLTCUTTING");
        assert_eq!(rq[2].activity_id, "ACT_MOVE_LOOT");
        assert!(warnings
            .iter()
            .any(|w| w.contains("CRT Helper") && w.contains("ACT_UNKNOWN_CHORE")));
    }

    /// Verify `NO_RESUME` matches all 50 `no_resume: true` activities in BN's
    /// `data/json/player_activities.json`, and verify tampered snapshots are
    /// rejected on both `0.209.0` and `Wave::CURRENT`.
    #[test]
    fn no_resume_matches_bn_and_tampered_snapshots_are_rejected() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/json/player_activities.json");
        let raw: Vec<Value> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let mut bn: Vec<String> = raw
            .into_iter()
            .filter(|v| v.get("no_resume").and_then(Value::as_bool) == Some(true))
            .filter_map(|v| v.get("id").and_then(Value::as_str).map(str::to_owned))
            .collect();
        bn.sort();
        let ours: Vec<String> = NO_RESUME.iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(ours, bn);
        assert!(!is_no_resume("ACT_FIRSTAID"));
        assert!(!is_no_resume("ACT_START_ENGINES"));

        let good = BacklogEntry {
            activity_id: "ACT_READ".into(),
            target: "manual_mechanics".into(),
            total_moves: 1000,
            remaining_moves: 500,
            no_resume: false,
            index: None,
            position: None,
            resident: None,
        };
        let mut w = test_world(Some(Wave::CURRENT));
        w.assign_backlog(good.clone()).unwrap();
        let base_json = serde_json::to_value(w.snapshot().unwrap()).unwrap();

        // 0.209.0 rejects non-empty backlog.
        let mut old = test_world(Some(Wave::of_release("0.209.0").unwrap()));
        let base_snap = serde_json::from_value(base_json.clone()).unwrap();
        assert!(old
            .restore_snapshot(&base_snap, |_| anyhow::bail!("no zones"))
            .is_err());

        // Helper to test tampered backlog entries against Wave::CURRENT.
        let rejects = |entries: Vec<BacklogEntry>| {
            let mut v = base_json.clone();
            v["backlog"] = json!({ "entries": entries });
            let snap = serde_json::from_value(v).unwrap();
            let mut target = test_world(Some(Wave::CURRENT));
            target
                .restore_snapshot(&snap, |_| anyhow::bail!("no zones"))
                .is_err()
        };

        assert!(rejects(vec![BacklogEntry {
            remaining_moves: 1001,
            ..good.clone()
        }]));
        assert!(rejects(vec![BacklogEntry {
            target: "bad\nline".into(),
            ..good.clone()
        }]));
        assert!(rejects(vec![BacklogEntry {
            position: Some(Point { x: 99, y: 99 }),
            ..good.clone()
        }]));
        assert!(rejects(vec![good; MAX_BACKLOG + 1]));
    }
}
