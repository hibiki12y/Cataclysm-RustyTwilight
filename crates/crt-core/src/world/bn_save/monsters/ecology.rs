//! Per-monster ecology imported from BN `monster::store` (`src/savegame_json.cpp`):
//! `faction`, `underwater`, `fish_population`, and `baby_timer`.
//!
//! Strictly gated on `gates::B_MONSTER_ECOLOGY`. Default values are omitted
//! from `NativeMonster` so released saves and ordinary monsters stay unchanged.

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use crate::{World, MOVES_PER_TURN};

const SECOND: u64 = MOVES_PER_TURN as u64;

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Per-monster ecological state from a BN save.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(in crate::world) struct Ecology {
    /// Monster faction override when different from the species `default_faction`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::world) faction: Option<String>,
    /// BN `monster::underwater`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) underwater: bool,
    /// BN `monster::fish_population` (kept from save and preserved unchanged).
    #[serde(skip_serializing_if = "is_zero")]
    pub(in crate::world) fish_population: u32,
    /// Remaining seconds until BN `monster::baby_timer` (0 when overdue at import).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::world) baby_due_s: Option<u32>,
}

impl Ecology {
    /// Parse ecology fields from a BN `RawMonster`. Returns `None` when every
    /// field matches its species default so nothing is serialized.
    pub(super) fn read(
        raw_faction: Option<&str>,
        underwater: bool,
        fish_population: i32,
        baby_timer: Option<i64>,
        imported_turn: u32,
        default_faction: &str,
    ) -> Result<Option<Self>> {
        ensure!(fish_population >= 0, "negative BN fish_population");
        let baby_due_s = match baby_timer {
            None => None,
            Some(t) if t < 0 => None,
            Some(t) => {
                let due_turn =
                    u32::try_from(t).map_err(|_| anyhow::anyhow!("invalid BN baby_timer"))?;
                Some(due_turn.saturating_sub(imported_turn))
            }
        };
        let faction = raw_faction
            .filter(|f| !f.is_empty() && *f != default_faction)
            .map(str::to_owned);
        let state = Self {
            faction,
            underwater,
            fish_population: fish_population as u32,
            baby_due_s,
        };
        if state == Self::default() {
            return Ok(None);
        }
        ensure!(state.valid(), "invalid BN monster ecology");
        Ok(Some(state))
    }

    pub(super) fn valid(&self) -> bool {
        let faction_ok = self.faction.as_deref().map_or(true, |f| {
            !f.is_empty() && f.len() <= 64 && !f.chars().any(char::is_control)
        });
        let baby_ok = self.baby_due_s.map_or(true, |s| s <= i32::MAX as u32);
        faction_ok && baby_ok && (self != &Self::default())
    }

    /// Remaining time until the imported birth date, in world moves.
    pub(in crate::world) fn baby_due_moves(&self) -> Option<u64> {
        self.baby_due_s.map(|s| u64::from(s).saturating_mul(SECOND))
    }
}

impl World<'_> {
    /// Imported `baby_timer` converted to moves from world start, if present.
    pub(in crate::world) fn imported_baby_due(&self, slot: usize) -> Option<u64> {
        let idx = self.monster_index(slot)?;
        self.zombies[idx]
            .native
            .as_ref()?
            .ecology
            .as_ref()?
            .baby_due_moves()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Default ecology values omit the record entirely; overriding any of
    /// `faction`, `underwater`, `fish_population`, or `baby_timer` keeps only
    /// the non-default fields.
    #[test]
    fn ecology_omits_defaults_and_preserves_overrides() {
        assert_eq!(
            Ecology::read(Some("zombie"), false, 0, Some(-1), 1000, "zombie").unwrap(),
            None
        );
        assert_eq!(
            Ecology::read(None, false, 0, None, 1000, "zombie").unwrap(),
            None
        );

        let e = Ecology::read(Some("player"), true, 17, Some(1300), 1000, "zombie")
            .unwrap()
            .unwrap();
        assert_eq!(e.faction.as_deref(), Some("player"));
        assert!(e.underwater);
        assert_eq!(e.fish_population, 17);
        assert_eq!(e.baby_due_s, Some(300));
        assert_eq!(e.baby_due_moves(), Some(300 * SECOND));

        // Overdue baby_timer clamps cleanly to 0 seconds remaining.
        let overdue = Ecology::read(None, false, 0, Some(999), 1000, "chicken")
            .unwrap()
            .unwrap();
        assert_eq!(overdue.baby_due_s, Some(0));
        assert_eq!(overdue.baby_due_moves(), Some(0));
    }

    /// Invalid negative `fish_population` and control-character factions are rejected.
    #[test]
    fn ecology_rejects_invalid_values() {
        assert!(Ecology::read(None, false, -1, None, 100, "fish").is_err());
        assert!(Ecology::read(Some("bad\nfac"), false, 0, None, 100, "fish").is_err());
    }

    /// `faction_of()` prefers `ecology.faction` over `default_faction` on
    /// `Wave::CURRENT` and falls back to `default_faction` on `0.209.0`;
    /// `imported_baby_due()` returns the converted move offset; and JSON
    /// round-trip preserves `fish_population` while omitting defaults.
    #[test]
    fn faction_override_baby_due_and_serde_round_trip() {
        use crate::{
            world::bn_save::monsters::NativeMonster, Catalog, MapSpec, Point, Survivor, Wave,
        };
        use serde_json::json;

        let e = Ecology::read(Some("player"), true, 17, Some(1300), 1000, "zombie")
            .unwrap()
            .unwrap();
        let raw = serde_json::to_value(&e).unwrap();
        assert_eq!(raw["faction"], json!("player"));
        assert_eq!(raw["underwater"], json!(true));
        assert_eq!(raw["fish_population"], json!(17));
        assert_eq!(raw["baby_due_s"], json!(300));
        let round: Ecology = serde_json::from_value(raw).unwrap();
        assert_eq!(round, e);

        // Default fields are omitted from JSON.
        let fish_only = Ecology::read(None, false, 3, None, 0, "fish")
            .unwrap()
            .unwrap();
        let raw_fish = serde_json::to_value(&fish_only).unwrap();
        assert_eq!(raw_fish, json!({"fish_population": 3}));

        let cat = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["FLAT","TRANSPARENT"]},
                {"type":"MONSTER","id":"mon_turncoat","name":"turncoat","default_faction":"zombie","speed":100,"hp":50}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
        let at = Point { x: 1, y: 0 };

        let check_wave = |wave: Wave, expected_faction: &str, expected_due: Option<u64>| {
            let mut w = World::new(spec.build(&cat).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&cat)).unwrap();
            w.spawn_monster(at, "mon_turncoat").unwrap();
            let slot = w.zombies[0].spawn_index;
            let native = NativeMonster {
                ecology: Some(e.clone()),
                ..serde_json::from_value(json!({
                    "position": {"x": at.x, "y": at.y},
                    "kind": "mon_turncoat",
                    "speed": null,
                    "credit": 0,
                    "mood": {"anger": null, "morale": null, "aggro_character": null, "player_anger": 0, "friendly": false},
                    "bleeding": 0,
                    "bleed_seconds": 0,
                    "stunned": 0,
                    "downed": 0,
                    "sap": 0,
                    "cooldowns": {},
                    "disabled": [],
                    "no_extra_death_drops": false,
                    "items": []
                }))
                .unwrap()
            };
            w.zombies[0].native = Some(std::sync::Arc::new(native));
            assert_eq!(w.faction_of(&w.zombies[0]), expected_faction);
            assert_eq!(w.imported_baby_due(slot), expected_due);
        };

        check_wave(Wave::CURRENT, "player", Some(300 * SECOND));
        check_wave(
            Wave::of_release("0.209.0").unwrap(),
            "zombie",
            Some(300 * SECOND),
        );
    }
}
