//! savegame_json.cpp writes alternating local points and computer records.
//! A legacy computer without a position cannot identify an interactive tile.

mod actions;

use actions::{ComputerAction, ComputerFailure, ConsoleOption};

use super::{offset, Abs, Chunk, Nearby, Point, Value, SUB};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Operation {
    DownloadSoftware,
    CompleteDisableExternalPower,
    RepeaterMod,
}

fn is_zero_i32(n: &i32) -> bool {
    *n == 0
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Console {
    at: [u16; 2],
    mission: i32,
    next_attempt: i64,
    actions: BTreeSet<Operation>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    security: i32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    alerts: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    access_denied: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    options: Vec<ConsoleOption>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    failures: Vec<ComputerFailure>,
}

impl Console {
    /// Whether this console carries fields added by `gates::B_TERMINALS`.
    pub(super) fn has_extended_state(&self) -> bool {
        !self.name.is_empty()
            || self.security != 0
            || self.alerts != 0
            || !self.access_denied.is_empty()
            || !self.options.is_empty()
            || !self.failures.is_empty()
    }

    /// True when the terminal has a positive security rating or its lockout
    /// timer (`next_attempt`) has not expired yet at `turn`.
    pub(super) fn is_locked(&self, turn: u32) -> bool {
        self.security > 0 || self.next_attempt > i64::from(turn)
    }
}

pub(super) fn read(value: &Value, terminals_enabled: bool) -> Result<Vec<Console>> {
    if value.is_null() || value.is_object() || value.is_string() {
        return Ok(vec![]);
    }
    let rows = value.as_array().context("invalid BN computers")?;
    ensure!(
        rows.len() % 2 == 0 && rows.len() <= 2 * usize::from(SUB * SUB),
        "invalid BN computer positions"
    );
    let mut result = vec![];
    let mut seen = BTreeSet::new();
    for pair in rows.chunks_exact(2) {
        let at = <[u16; 2]>::deserialize(&pair[0])?;
        ensure!(
            at[0] < SUB && at[1] < SUB && seen.insert(at),
            "invalid BN computer position"
        );
        let c = &pair[1];
        if c.is_string() {
            continue;
        }
        let mission = c
            .get("mission")
            .map(i32::deserialize)
            .transpose()?
            .unwrap_or(-1);
        ensure!(mission == -1 || mission > 0, "invalid BN computer mission");
        let security = c
            .get("security")
            .map(i32::deserialize)
            .transpose()?
            .unwrap_or(0);
        let next_attempt = c
            .get("next_attempt")
            .map(i64::deserialize)
            .transpose()?
            .unwrap_or(0);

        if !terminals_enabled {
            if security != 0 {
                continue;
            }
            let mut actions = BTreeSet::new();
            for option in c["options"].as_array().into_iter().flatten() {
                if option["security"].as_i64() != Some(0) {
                    continue;
                }
                if let Ok(action) = Operation::deserialize(&option["action"]) {
                    actions.insert(action);
                }
            }
            if !actions.is_empty() {
                result.push(Console {
                    at,
                    mission,
                    next_attempt,
                    actions,
                    name: String::new(),
                    security: 0,
                    alerts: 0,
                    access_denied: String::new(),
                    options: Vec::new(),
                    failures: Vec::new(),
                });
            }
            continue;
        }

        let name = c
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let alerts = c
            .get("alerts")
            .map(u32::deserialize)
            .transpose()?
            .unwrap_or(0);
        let access_denied = c
            .get("access_denied")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let mut actions = BTreeSet::new();
        let mut options = Vec::new();
        for option in c["options"].as_array().into_iter().flatten() {
            let opt_security = option
                .get("security")
                .map(i32::deserialize)
                .transpose()?
                .unwrap_or(0);
            let opt_name = option
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let action = ComputerAction::deserialize(&option["action"])
                .context("unknown BN computer action")?;
            if security == 0 && opt_security == 0 {
                if let Some(op) = action.as_operation() {
                    actions.insert(op);
                }
            }
            options.push(ConsoleOption {
                name: opt_name,
                action,
                security: opt_security,
            });
        }
        let mut failures = Vec::new();
        for failure in c["failures"].as_array().into_iter().flatten() {
            let kind = if failure.is_object() {
                ComputerFailure::deserialize(&failure["action"])
                    .context("unknown BN computer failure")?
            } else {
                ComputerFailure::deserialize(failure).context("unknown BN computer failure")?
            };
            failures.push(kind);
        }
        if !actions.is_empty()
            || !options.is_empty()
            || security > 0
            || alerts > 0
            || next_attempt > 0
            || !failures.is_empty()
        {
            result.push(Console {
                at,
                mission,
                next_attempt,
                actions,
                name,
                security,
                alerts,
                access_denied,
                options,
                failures,
            });
        }
    }
    Ok(result)
}

impl Chunk {
    fn console_tile(&self, [x, y]: [u16; 2]) -> bool {
        if x >= SUB || y >= SUB {
            return false;
        }
        let mut index = y * SUB + x;
        for (id, count) in &self.terrain {
            if index < *count {
                return id == "t_console";
            }
            index -= *count;
        }
        false
    }
    pub(super) fn validate_consoles(&self, terminals_enabled: bool) -> Result<()> {
        let mut seen = BTreeSet::new();
        ensure!(
            self.consoles
                .iter()
                .all(|c| (c.mission == -1 || c.mission > 0)
                    && c.at[0] < SUB
                    && c.at[1] < SUB
                    && seen.insert(c.at)
                    && c.security >= 0
                    && c.options.iter().all(|o| o.security >= 0)
                    && (c.security == 0 || c.actions.is_empty())
                    && (terminals_enabled || !c.has_extended_state())
                    && (!c.actions.is_empty() || c.has_extended_state() || c.next_attempt > 0)),
            "invalid BN mission console"
        );
        Ok(())
    }
}

impl Nearby {
    pub(super) fn consoles(
        &self,
        uid: i32,
        action: Operation,
        turn: u32,
    ) -> impl Iterator<Item = Abs> + '_ {
        self.chunks.iter().flat_map(move |chunk| {
            chunk.consoles.iter().filter_map(move |c| {
                if c.is_locked(turn)
                    || !c.actions.contains(&action)
                    || !(c.mission == uid
                        || c.mission == -1 && action != Operation::DownloadSoftware)
                    || !chunk.console_tile(c.at)
                {
                    return None;
                }
                let Point { x, y } = offset(chunk.at, c.at[0], c.at[1]).ok()?;
                Some([
                    self.origin[0] + i32::from(x),
                    self.origin[1] + i32::from(y),
                    self.origin[2],
                ])
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ALL_ACTIONS: [&str; 49] = [
        "amigara_log",
        "amigara_start",
        "blood_anal",
        "cascade",
        "complete_disable_external_power",
        "conveyor",
        "data_anal",
        "deactivate_shock_vent",
        "disconnect",
        "download_software",
        "elevator_on",
        "emerg_mess",
        "emerg_ref_center",
        "extract_rad_source",
        "geiger",
        "irradiator",
        "list_bionics",
        "lock",
        "map_sewer",
        "map_subway",
        "maps",
        "miss_disarm",
        "open",
        "open_disarm",
        "portal",
        "radio_archive",
        "release",
        "release_bionics",
        "release_disarm",
        "repeater_mod",
        "research",
        "sample",
        "shutters",
        "sr1_mess",
        "sr2_mess",
        "sr3_mess",
        "sr4_mess",
        "srcf_1_mess",
        "srcf_2_mess",
        "srcf_3_mess",
        "srcf_elevator",
        "srcf_seal",
        "srcf_seal_order",
        "terminate",
        "toll",
        "tower_unresponsive",
        "unlock",
        "unlock_disarm",
        "unlock_labpass",
    ];

    const ALL_FAILURES: [&str; 10] = [
        "alarm",
        "amigara",
        "damage",
        "destroy_blood",
        "destroy_data",
        "manhacks",
        "pump_explode",
        "pump_leak",
        "secubots",
        "shutdown",
    ];

    /// Every `computer_action` and `computer_failure_type` from `src/computer.h`
    /// parses with its original display text, unsupported commands are marked
    /// non-selectable with a reason, secured consoles import locked, and
    /// earlier waves omit the extended state.
    #[test]
    fn parses_all_bn_commands_failures_security_and_wave_gate() {
        let options: Vec<Value> = ALL_ACTIONS
            .iter()
            .enumerate()
            .map(|(i, act)| {
                json!({
                    "name": format!("Run {act}"),
                    "action": act,
                    "security": if i % 3 == 0 { 2 } else { 0 }
                })
            })
            .collect();
        let failures: Vec<Value> = ALL_FAILURES
            .iter()
            .map(|f| json!({ "action": f }))
            .collect();
        let raw = json!([
            [1, 1],
            {
                "name": "CRT Every Command",
                "security": 0,
                "alerts": 0,
                "next_attempt": 0,
                "options": options,
                "failures": failures
            },
            [2, 1],
            {
                "name": "Lab Terminal Omega",
                "security": 5,
                "alerts": 1,
                "next_attempt": 1000,
                "access_denied": "ERROR! Access denied!",
                "options": [
                    { "name": "Open Release Bays", "action": "release", "security": 3 },
                    { "name": "Download Software", "action": "download_software", "security": 0 }
                ],
                "failures": [{ "action": "secubots" }]
            }
        ]);

        // Enabled wave: parses everything, preserves names, keeps secured locked.
        let consoles = read(&raw, true).unwrap();
        assert_eq!(consoles.len(), 2);
        let all = &consoles[0];
        assert_eq!(all.name, "CRT Every Command");
        assert_eq!(all.options.len(), ALL_ACTIONS.len());
        assert_eq!(all.failures.len(), ALL_FAILURES.len());
        assert_eq!(all.options[0].name, "Run amigara_log");
        let cascade = all
            .options
            .iter()
            .find(|o| o.name == "Run cascade")
            .unwrap();
        assert!(!cascade.action.is_supported());
        assert!(!cascade.selectable(false));
        assert!(cascade.disabled_reason(false).is_some());

        let secured = &consoles[1];
        assert_eq!(secured.security, 5);
        assert_eq!(secured.alerts, 1);
        assert_eq!(secured.access_denied, "ERROR! Access denied!");
        assert!(secured.is_locked(0));
        assert!(secured.is_locked(999));
        assert!(secured.is_locked(1000)); // security > 0 stays locked
        assert!(secured.actions.is_empty()); // never exposed as open mission console
        assert!(!secured.options[1].selectable(secured.is_locked(0)));
        assert!(secured.options[1]
            .disabled_reason(secured.is_locked(0))
            .is_some());

        // Round-trip JSON preserves all fields.
        let encoded = serde_json::to_value(&consoles).unwrap();
        let decoded: Vec<Console> = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, consoles);

        // Disabled wave (0.209.0): ignores secured console and omits new fields.
        let legacy = read(&raw, false).unwrap();
        assert_eq!(legacy.len(), 1);
        assert!(!legacy[0].has_extended_state());
        assert_eq!(legacy[0].actions.len(), 2);
        assert!(legacy[0]
            .actions
            .contains(&Operation::CompleteDisableExternalPower));
        assert!(legacy[0].actions.contains(&Operation::RepeaterMod));
        let legacy_json = serde_json::to_value(&legacy[0]).unwrap();
        assert!(legacy_json.get("name").is_none());
        assert!(legacy_json.get("security").is_none());
        assert!(legacy_json.get("options").is_none());
        assert!(legacy_json.get("failures").is_none());
    }

    /// `validate_consoles` rejects extended console state before
    /// `B_TERMINALS`, negative security ratings, and secured consoles with
    /// open `actions`; `Nearby::consoles()` hides secured/locked consoles and
    /// exposes unlocked ones once `turn >= next_attempt`.
    #[test]
    fn validate_consoles_and_lock_filtering() {
        let raw = json!([
            [1, 0],
            {
                "name": "Secured",
                "security": 3,
                "options": [{ "name": "Mod", "action": "repeater_mod", "security": 0 }]
            },
            [2, 0],
            {
                "name": "Tripped",
                "security": 0,
                "next_attempt": 500,
                "options": [{ "name": "Mod", "action": "repeater_mod", "security": 0 }]
            }
        ]);
        let parsed = read(&raw, true).unwrap();
        let make_chunk = |consoles: Vec<Console>| Chunk {
            sky: None,
            bare: None,
            consoles,
            at: Point { x: 0, y: 0 },
            terrain: vec![("t_console".into(), SUB * SUB)],
            temperature: 0,
            radiation: vec![],
            furniture: vec![],
            traps: vec![],
        };

        // Extended state accepted when enabled, rejected when disabled.
        assert!(make_chunk(parsed.clone()).validate_consoles(true).is_ok());
        assert!(make_chunk(parsed.clone()).validate_consoles(false).is_err());

        // Negative security rejected.
        let mut neg = parsed.clone();
        neg[0].security = -1;
        assert!(make_chunk(neg).validate_consoles(true).is_err());

        // Negative option security rejected.
        let mut neg_opt = parsed.clone();
        neg_opt[0].options[0].security = -2;
        assert!(make_chunk(neg_opt).validate_consoles(true).is_err());

        // Secured console carrying open actions rejected.
        let mut leaky = parsed.clone();
        leaky[0].actions.insert(Operation::RepeaterMod);
        assert!(make_chunk(leaky).validate_consoles(true).is_err());

        // Nearby::consoles() hides secured and locked consoles, then reveals
        // the unlocked console once turn >= next_attempt.
        let area = Nearby {
            origin: [0, 0, 0],
            chunks: vec![make_chunk(parsed)],
            conditions: None,
            ground: vec![],
            references: Default::default(),
            carried: vec![],
            actors: Default::default(),
            boarding: None,
            grab: None,
            held: None,
            fleet: vec![],
            extras: None,
            fish_traps: Vec::new(),
            runs: Vec::new(),
        };
        assert_eq!(area.consoles(-1, Operation::RepeaterMod, 499).count(), 0);
        let open: Vec<_> = area.consoles(-1, Operation::RepeaterMod, 500).collect();
        assert_eq!(open, vec![[2, 0, 0]]);
    }
}
