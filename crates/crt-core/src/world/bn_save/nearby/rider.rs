//! BN saves the sum of dodge bonuses, without a separate rider flag.
//! Only interpret an unambiguous change of mount before process_turn.
use super::super::effects::RiderChange;
use super::{BnSave, Catalog};
use serde::Deserialize;
use serde_json::Value;

impl BnSave {
    pub(in crate::world::bn_save) fn valid_rider_change(&self, change: RiderChange) -> bool {
        let Some(area) = &self.nearby else {
            return false;
        };
        let Some(player) = self.position.and_then(|p| area.local(p)) else {
            return false;
        };
        let Some(actor) = area.actors.states.iter().find(|a| a.position == change.at) else {
            return false;
        };
        if !self.includes_native_mounted_combat()
            || self.selected_style.is_some()
            || !self.profile.traits.is_empty()
            || self.profile.items.iter().any(|i| i.flags.is_empty())
            || !self.progress.as_ref().is_some_and(|p| p.unmodified_rider())
            || actor.archived
            || !actor.mood.friendly
            || !actor.pet.is_some_and(|p| p.rider != change.fallen)
            || !actor.evolution.is_some_and(|e| e.effect_pet)
        {
            return false;
        }
        if change.fallen {
            // A successful attempt to stand can already have erased downed.
            change.moves < 0
                && actor.ai_waiting == Some(5)
                && player
                    .x
                    .abs_diff(change.at.x)
                    .max(player.y.abs_diff(change.at.y))
                    == 1
                && !area
                    .actors
                    .states
                    .iter()
                    .any(|m| m.pet.is_some_and(|p| p.rider))
        } else {
            change.moves <= 0 && change.at == player
        }
    }

    pub(super) fn read_rider_change(&mut self, body: &Value, data: &Catalog) {
        let Some(change) = self.rider_change(body, data) else {
            return;
        };
        if let Some(effects) = self.actors.as_mut().and_then(|a| a.effects.as_mut()) {
            effects.rider_change = Some(change);
        }
    }

    fn rider_change(&self, body: &Value, data: &Catalog) -> Option<RiderChange> {
        let p = &body["player"];
        let moves = i32::deserialize(&p["moves"]).ok()?;
        let fallen = p.get("mounted_creature").is_none();
        if moves > 0
            || p["dodge_bonus"].as_f64()? != if fallen { -4. } else { 0. }
            || ["worn", "traits", "my_bionics"].iter().any(|&k| {
                p.get(k)
                    .is_some_and(|v| !v.as_array().is_some_and(Vec::is_empty))
            })
            || p["mutations"].as_object().is_some_and(|m| {
                m.keys().any(|id| {
                    !data
                        .mutation(id)
                        .is_some_and(|d| d.debug && d.effects.dodge_modifier == 0.)
                })
            })
            || p["effects"]
                .as_object()
                .is_some_and(|e| e.keys().any(|k| !matches!(k.as_str(), "riding" | "downed")))
            || [
                &p["martial_arts_data"]["style_selected"],
                &p["style_selected"],
            ]
            .iter()
            .any(|v| !v.is_null() && *v != "style_none")
        {
            return None;
        }
        let area = self.nearby.as_ref()?;
        let player = area.local(self.position?)?;
        let mut candidates = body["active_monsters"].as_array()?.iter().filter_map(|m| {
            if fallen && m["mounted_player_id"] != -1 {
                return None;
            }
            let at = area.local(<[i32; 3]>::deserialize(&m["pos_abs"]).ok()?)?;
            if player.x.abs_diff(at.x).max(player.y.abs_diff(at.y)) != u16::from(fallen) {
                return None;
            }
            let change = RiderChange { at, moves, fallen };
            self.valid_rider_change(change).then_some(change)
        });
        let change = candidates.next()?;
        candidates.next().is_none().then_some(change)
    }
}
