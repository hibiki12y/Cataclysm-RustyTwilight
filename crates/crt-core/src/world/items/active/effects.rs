//! Rare running-tool effects from BN `src/iuse.cpp`:
//! - `FOODPERSON`: emits a `foodperson_mask` speech sound (vol 17 or 65 per
//!   `data/json/speech.jsonc`) once per minute while active.
//! - `BULLET_VIBE_ON`: grants `MORALE_FEELING_GOOD` (+1, cap 30, 20m/10m) and
//!   +1 fatigue every 2 minutes while carried; shuts off if `fatigue > 1000`
//!   (dead tired).
//! - `NOTE_BIONICS`: shuts off and reverts when out of charges.
//! - `DIMENSIONAL_ANCHOR`: permitted to run (flag removed from `FLAGS`).

use super::{Place, World};
use crate::character::{MoraleGain, MoraleSubject};
use crate::random::Random;
use crate::world::gates;

const MINUTE: u64 = 60;
const TWO_MINUTES: u64 = 120;
const DEAD_TIRED_FATIGUE: i32 = 1000;
/// `data/json/speech.jsonc`: 1 entry at volume 17, 6 entries at volume 65.
const FOODPERSON_VOLUMES: [u8; 7] = [17, 65, 65, 65, 65, 65, 65];

impl World<'_> {
    /// Tick rare periodic effects of running tools (`FOODPERSON`,
    /// `BULLET_VIBE_ON`, `NOTE_BIONICS`). Gated on
    /// [`gates::ITEMS_RUNNING_EFFECTS`].
    pub(super) fn tick_running_effects(&mut self, from: u64, to: u64) {
        if !self.in_wave(gates::ITEMS_RUNNING_EFFECTS) || to <= from {
            return;
        }
        let ids = self.running_tools();
        for id in ids {
            let Some(kind) = self.tool_kind(id) else {
                continue;
            };
            let Some(place) = self.place(id) else {
                continue;
            };
            let actions: Vec<String> = self
                .item_definition(kind)
                .map(|def| def.uses.values().map(|a| a.action.clone()).collect())
                .unwrap_or_default();
            for action in actions {
                match action.as_str() {
                    "FOODPERSON" => self.tick_foodperson(id, place, from, to),
                    "BULLET_VIBE_ON" => self.tick_bullet_vibe(id, kind, place, from, to),
                    "NOTE_BIONICS" => self.tick_note_bionics(id, kind, place),
                    "RADIO_ON" => self.tick_loud_device(id, place, to, true),
                    "NOISE_EMITTER_ON" => self.tick_loud_device(id, place, to, false),
                    _ => {}
                }
            }
        }
    }

    fn tick_foodperson(&mut self, id: u64, place: Place, from: u64, to: u64) {
        if !self.senses_enabled() {
            return;
        }
        let first = from / MINUTE + 1;
        let last = to / MINUTE;
        if last < first {
            return;
        }
        let at = match place {
            Place::Carried => self.player,
            Place::Ground(p) | Place::Cargo(p, _) => p,
        };
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        for min in first..=last {
            let idx = Random(seed ^ id.rotate_left(32) ^ min ^ 0x464f_4f44_5045_5253)
                .below(FOODPERSON_VOLUMES.len() as u64) as usize;
            let _ = self.emit_sound(at, FOODPERSON_VOLUMES[idx]);
        }
    }

    fn tick_bullet_vibe(&mut self, id: u64, kind: crate::Item, place: Place, from: u64, to: u64) {
        if !matches!(place, Place::Carried) {
            return;
        }
        if self.needs.as_ref().map_or(0, |n| n.fatigue) > DEAD_TIRED_FATIGUE {
            self.revert_suffix_tool(id, kind);
            return;
        }
        let first = from / TWO_MINUTES + 1;
        let last = to / TWO_MINUTES;
        for _ in first..=last {
            if let Some(needs) = &mut self.needs {
                needs.charge_needs(0, 0, 1);
            }
            let _ = self.add_morale(&MoraleGain {
                kind: "morale_feeling_good",
                subject: MoraleSubject::None,
                bonus: 1,
                max: 30,
                lasts: 20 * 60,
                fades: 10 * 60,
                capped: true,
            });
        }
    }

    fn tick_note_bionics(&mut self, id: u64, kind: crate::Item, place: Place) {
        if !matches!(place, Place::Carried) {
            return;
        }
        if self.running_charges(id) == Some(0) {
            self.revert_suffix_tool(id, kind);
        }
    }

    fn revert_suffix_tool(&mut self, id: u64, kind: crate::Item) {
        let base_id = {
            let full = self.item_id(kind);
            full.rfind('_').map(|i| full[..i].to_owned())
        };
        let target = self
            .item_definition(kind)
            .and_then(|d| d.revert_to.as_deref())
            .or(base_id.as_deref())
            .and_then(|name| self.map.catalog().item_kind(name));
        self.set_running(id, None);
        self.eject_tool_cell(id);
        if let Some(to) = target {
            self.retype(id, to);
        }
        self.invalidate_visibility();
    }
}
