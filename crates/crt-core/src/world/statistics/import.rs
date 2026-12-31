//! The counters of a BN save (`stats_tracker`, `kill_tracker` and the times of
//! `savegame.cpp`). No world is needed. A damaged entry is left out, and a
//! save is never refused because of its statistics.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::ledger::{valid_name, Gait, Happening, Statistics};

/// The one warning for entries that could not be read.
const UNREADABLE: &str = "Unreadable entries in the BN statistics were omitted.";

/// BN writes every field of an event as a pair of two texts.
type Data<'v> = &'v serde_json::Map<String, Value>;

/// The counters of the survivor. `root` is the body of the save; `turn` was
/// taken out of it before, and `player_id` is `player.id`.
pub(in crate::world) fn read(
    root: &Value,
    turn: u32,
    player_id: Option<i64>,
    warnings: &mut BTreeSet<String>,
) -> Statistics {
    let mut result = Statistics::default();
    let mut unreadable = false;
    let time = |key: &str| root[key].as_i64();
    let cataclysm = time("calendar_start").unwrap_or(0);
    let since = |start: i64| u64::try_from(i64::from(turn).saturating_sub(start)).unwrap_or(0);
    result.survived_before = since(cataclysm);
    // BN uses the start of the cataclysm for a save without `game_start`.
    result.played_before = since(time("game_start").unwrap_or(cataclysm));
    let kills = read_events(root, player_id, &mut result, &mut unreadable);
    read_kills(root, kills, &mut result, &mut unreadable);
    if unreadable {
        warnings.insert(UNREADABLE.to_owned());
    }
    result
}

/// Returns the monster kills of the events, so that the kill tracker can be
/// merged with them.
fn read_events(
    root: &Value,
    player_id: Option<i64>,
    result: &mut Statistics,
    unreadable: &mut bool,
) -> BTreeMap<String, u64> {
    let mut kills = BTreeMap::new();
    let tracker = &root["stats_tracker"];
    if tracker.is_null() {
        return kills;
    }
    let data = tracker.as_object().and_then(|t| match t.get("data") {
        None => Some(None),
        Some(data) => data.as_object().map(Some),
    });
    let Some(data) = data else {
        *unreadable = true;
        return kills;
    };
    let Some(data) = data else {
        return kills;
    };
    let avatar = player_id.or_else(|| only_avatar(data));
    for (kind, events) in data {
        // Who did it, if the event of this kind names a character.
        let actor = match kind.as_str() {
            "avatar_moves" => None,
            "character_kills_monster" => Some("killer"),
            "character_takes_damage"
            | "character_heals_damage"
            | "character_gets_headshot"
            | "character_wakes_up"
            | "gains_skill_level"
            | "consumes_marloss_item"
            | "crosses_marloss_threshold"
            | "crosses_mutation_threshold"
            | "crosses_mycus_threshold"
            | "exhumes_grave"
            | "triggers_alarm" => Some("character"),
            _ => continue,
        };
        let Some(rows) = events["event_counts"].as_array() else {
            *unreadable = true;
            continue;
        };
        for row in rows {
            let parsed = row.as_array().filter(|pair| pair.len() == 2);
            let parsed = parsed.and_then(|pair| Some((pair[0].as_object()?, pair[1].as_i64()?)));
            let Some((fields, count)) = parsed else {
                *unreadable = true;
                continue;
            };
            let Ok(count) = u64::try_from(count) else {
                continue;
            };
            if count == 0 {
                continue;
            }
            if let Some(actor) = actor {
                let Some(id) = number(fields, actor) else {
                    *unreadable = true;
                    continue;
                };
                if Some(id) != avatar {
                    continue;
                }
            }
            // An event without damage changes no total.
            if matches!(
                kind.as_str(),
                "character_takes_damage" | "character_heals_damage"
            ) && number(fields, "damage") == Some(0)
            {
                continue;
            }
            match happening(kind, fields).filter(Happening::valid) {
                Some(Happening::Kill { monster }) => {
                    let sum: &mut u64 = kills.entry(monster).or_insert(0);
                    *sum = sum.saturating_add(count);
                }
                Some(event) => result.add(event, count),
                None => *unreadable = true,
            }
        }
    }
    kills
}

/// Without `player.id`, the only `game_start` event names the avatar.
fn only_avatar(data: Data) -> Option<i64> {
    match data.get("game_start")?["event_counts"]
        .as_array()?
        .as_slice()
    {
        [row] => number(row[0].as_object()?, "avatar_id"),
        _ => None,
    }
}

fn field<'v>(fields: Data<'v>, name: &str) -> Option<&'v str> {
    fields.get(name)?.as_array()?.get(1)?.as_str()
}

fn number(fields: Data, name: &str) -> Option<i64> {
    field(fields, name)?.parse().ok()
}

fn happening(kind: &str, fields: Data) -> Option<Happening> {
    let text = |name: &str| field(fields, name).map(str::to_owned);
    let amount = || u32::try_from(number(fields, "damage")?).ok();
    Some(match kind {
        "avatar_moves" => Happening::Move {
            terrain: text("terrain")?,
            mount: text("mount")?,
            gait: Gait::from_id(field(fields, "movement_mode")?)?,
            underwater: match field(fields, "underwater")? {
                "0" => false,
                "1" => true,
                _ => return None,
            },
            z: i8::try_from(number(fields, "z")?).ok()?,
        },
        "character_kills_monster" => Happening::Kill {
            monster: text("victim_type")?,
        },
        "character_takes_damage" => Happening::Hurt { amount: amount()? },
        "character_heals_damage" => Happening::Healed {
            amount: number(fields, "damage")?,
        },
        "character_gets_headshot" => Happening::Headshot,
        "character_wakes_up" => Happening::WokeUp,
        "gains_skill_level" => Happening::SkillLevel {
            skill: text("skill")?,
            level: u8::try_from(number(fields, "new_level")?).ok()?,
        },
        "crosses_mutation_threshold" => Happening::Threshold {
            category: text("category")?,
        },
        "consumes_marloss_item" => Happening::MarlossItem {
            item: text("itype")?,
        },
        "crosses_marloss_threshold" => Happening::MarlossThreshold,
        "crosses_mycus_threshold" => Happening::MycusThreshold,
        "exhumes_grave" => Happening::ExhumesGrave,
        "triggers_alarm" => Happening::TriggersAlarm,
        "destroys_triffid_grove" => Happening::DestroysTriffidGrove,
        _ => return None,
    })
}

/// The kill tracker, or the top-level members of older saves. Per monster the
/// larger of its count and that of the events stands.
fn read_kills(
    root: &Value,
    mut kills: BTreeMap<String, u64>,
    result: &mut Statistics,
    unreadable: &mut bool,
) {
    let tracker = match &root["kill_tracker"] {
        Value::Object(_) => &root["kill_tracker"],
        Value::Null => root,
        _ => {
            *unreadable = true;
            root
        }
    };
    match &tracker["kills"] {
        Value::Null => {}
        Value::Object(rows) => {
            for (monster, count) in rows {
                match count.as_i64() {
                    Some(count) if valid_name(monster) => {
                        let sum = kills.entry(monster.clone()).or_insert(0);
                        *sum = (*sum).max(u64::try_from(count).unwrap_or(0));
                    }
                    _ => *unreadable = true,
                }
            }
        }
        _ => *unreadable = true,
    }
    for (monster, count) in kills {
        result.add(Happening::Kill { monster }, count);
    }
    match &tracker["npc_kills"] {
        Value::Null => {}
        Value::Array(names) => {
            // The events name the same people, so only this list counts.
            for name in names {
                let event = name.as_str().map(|name| Happening::KillPerson {
                    name: name.to_owned(),
                });
                match event.filter(Happening::valid) {
                    Some(event) => result.add(event, 1),
                    None => *unreadable = true,
                }
            }
        }
        _ => *unreadable = true,
    }
}

#[cfg(test)]
mod tests;
