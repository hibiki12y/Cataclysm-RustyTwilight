//! Only decode effect forms with an implemented receiver. BN dispatches
//! talk effects here without applying the outer conversation opinion.
use super::super::data::{effects, text};
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Serialize)]
pub struct MissionEvents {
    #[serde(skip)]
    pub(in crate::world::community) rewards: super::rewards::Program,
    pub accepted: String,
    pub inquire: String,
    pub failure: String,
    pub(super) start: Vec<Effect>,
    pub(super) end: Vec<Effect>,
    pub(in crate::world::community) lethal_failure: bool,
    pub(in crate::world::community) world_target: bool,
    /// A location hint for an ordinary real item. Never replay a map update.
    #[serde(skip)]
    pub(super) mapped_item: bool,
    pub(super) add_mission: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) enum Effect {
    Variable {
        npc: bool,
        key: String,
        change: Change,
    },
    Follow,
    FollowOnly,
    StopFollowing,
    Guard,
    StopGuard,
}

#[derive(Clone, Debug, Serialize)]
pub(super) enum Change {
    Set(String),
    Adjust(i32),
    Remove,
}

fn effect(value: &Value) -> Option<Effect> {
    if let Some(name) = value.as_str() {
        return Some(match name {
            "follow" => Effect::Follow,
            "follow_only" => Effect::FollowOnly,
            "stop_following" => Effect::StopFollowing,
            "assign_guard" => Effect::Guard,
            "stop_guard" => Effect::StopGuard,
            _ => return None,
        });
    }
    let (name, base) = value.as_object()?.iter().find(|(key, _)| {
        matches!(
            key.as_str(),
            "u_add_var"
                | "npc_add_var"
                | "u_adjust_var"
                | "npc_adjust_var"
                | "u_lose_var"
                | "npc_lose_var"
        )
    })?;
    let change = if name.ends_with("add_var") {
        Change::Set(value["value"].as_str()?.to_owned())
    } else if name.ends_with("adjust_var") {
        Change::Adjust(i32::try_from(value["adjustment"].as_i64()?).ok()?)
    } else {
        Change::Remove
    };
    let mut key = String::from("npctalk_var");
    for part in [
        text(&value["type"]),
        text(&value["context"]),
        base.as_str()?,
    ] {
        if !part.is_empty() {
            key.push('_');
            key.push_str(part);
        }
    }
    Some(Effect::Variable {
        npc: name.starts_with("npc_"),
        key,
        change,
    })
}

impl MissionEvents {
    pub(in crate::world::community) fn read(row: &Value) -> Self {
        let dialogue = &row["dialogue"];
        let start = &row["start"];
        Self {
            rewards: super::rewards::Program::read(row),
            accepted: text(&dialogue["accepted"]).into(),
            inquire: text(&dialogue["inquire"]).into(),
            failure: text(&dialogue["failure"]).into(),
            start: effects(&start["effect"]).filter_map(effect).collect(),
            end: effects(&row["end"]["effect"]).filter_map(effect).collect(),
            lethal_failure: effects(&row["fail"]["effect"]).any(|v| v == "npc_die"),
            add_mission: effects(&row["end"]["effect"])
                .find_map(|v| v["add_mission"].as_str().map(str::to_owned)),
            mapped_item: row["goal"] == "MGOAL_FIND_ITEM"
                && start.get("assign_mission_target").is_some()
                && start.get("update_mapgen").is_none(),
            world_target: start.is_string()
                || start.get("assign_mission_target").is_some()
                || start.get("reveal_om_ter").is_some()
                || start.get("update_mapgen").is_some(),
        }
    }
    pub fn has_variable_effects(&self) -> bool {
        self.start
            .iter()
            .chain(&self.end)
            .any(|e| matches!(e, Effect::Variable { .. }))
    }
}
