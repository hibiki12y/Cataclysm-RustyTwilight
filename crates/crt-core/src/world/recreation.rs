//! Music: musical instruments, portable music players and vehicle stereos.
//! Games and meditation are jobs of the work engine, in [`jobs`].
//!
//! Matches BN `musical_instrument_actor::use`, `iuse::mp3_on` and
//! `iuse::play_music`. A music player that plays is a running tool; only the
//! instruments that are played are saved here.
use std::collections::BTreeSet;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{features::subsystem::Subsystem, gates, World, MOVES_PER_TURN};
use crate::{
    catalog::{Instrument, ItemDefinition},
    character::{MoraleGain, MoraleSubject},
    work::Words,
    CombatCondition, UseRule,
};

pub(in crate::world) mod jobs;
pub mod minigames;

/// BN `MORALE_MUSIC` duration and decay.
const MUSIC_MORALE_LASTS: i32 = 5 * 60;
const MUSIC_MORALE_FADES: i32 = 2 * 60;
/// BN `MP3_ON` volume and morale cap.
const MP3_VOLUME: u8 = 40;
const MP3_MORALE_CAP: i32 = 20;
/// BN vehicle stereo morale cap.
pub(super) const STEREO_MORALE_CAP: i32 = 30;
/// No morale of music is higher, so more seconds at once change nothing.
const MOST_SECONDS: u64 = 60;
/// BN turns a music player off in this time.
const OFF_MOVES: u32 = 200;

/// The instruments that are played. Empty state is omitted from snapshots.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Recreation {
    instruments: BTreeSet<u64>,
}

impl Subsystem for Recreation {
    fn wave() -> u16 {
        gates::SM_RECREATION
    }

    fn pass(world: &mut World<'_>, start: u64) {
        let second = u64::from(MOVES_PER_TURN);
        let seconds = (world.elapsed_moves / second).saturating_sub(start / second);
        if seconds > 0 && world.hp != 0 {
            world.play_music_sources(seconds.min(MOST_SECONDS));
        }
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(!self.instruments.is_empty(), "empty recreation state");
        // An action without time can take an instrument away before the next
        // second stops its music.
        for &id in &self.instruments {
            ensure!(
                (1..=world.items.last_id).contains(&id),
                "music of an unknown item"
            );
        }
        Ok(())
    }
}

/// Whether the type is a music player that CRT can leave running. The devices
/// that read digital media need rules of their own.
pub(super) fn plays_music(def: &ItemDefinition) -> bool {
    !def.flags.contains("DIGITAL_READER") && def.uses.values().any(|a| a.action == "MP3_ON")
}

impl World<'_> {
    /// Shared BN `iuse::play_music` morale hook used by `MP3_ON` and vehicle
    /// stereos (`Speaker::Stereo`).
    pub(in crate::world) fn hear_music(&mut self, volume: u8, max_morale: i32) {
        if !self.in_wave(gates::SM_RECREATION) {
            return;
        }
        if volume > 0 {
            self.noise(self.player, volume, self.elapsed_moves);
        }
        self.music_morale(max_morale, 1);
    }

    /// One point of BN `MORALE_MUSIC` for each of `seconds`, up to the cap of
    /// the source. A bad player costs morale.
    fn music_morale(&mut self, max_morale: i32, seconds: u64) {
        let asleep = self.needs.as_ref().is_some_and(|n| n.sleeping);
        if asleep || self.is_deaf() || self.elapsed_moves == 0 {
            return;
        }
        for _ in 0..seconds {
            // A game without morale has nothing to gain.
            let _ = self.add_morale(&MoraleGain {
                kind: "morale_music",
                subject: MoraleSubject::None,
                bonus: if max_morale > 0 { 1 } else { -1 },
                max: max_morale,
                lasts: MUSIC_MORALE_LASTS,
                fades: MUSIC_MORALE_FADES,
                capped: true,
            });
        }
    }

    fn instrument_rule(&self, item: u64) -> Option<Instrument> {
        let kind = self.instance(item)?.kind;
        self.uses_of(kind)
            .into_iter()
            .flatten()
            .find_map(|(_, a)| match &a.rule {
                UseRule::Instrument(rule) => Some((**rule).clone()),
                _ => None,
            })
    }

    /// Whether the survivor plays this instrument now.
    pub fn playing_instrument(&self, item: u64) -> bool {
        let state = self.features.recreation.as_ref();
        state.is_some_and(|r| r.instruments.contains(&item))
    }

    /// BN's effect `playing_instrument` slows by the strongest instrument.
    pub(super) fn instrument_speed_penalty(&self) -> u32 {
        let Some(state) = &self.features.recreation else {
            return 0;
        };
        let penalties = state
            .instruments
            .iter()
            .filter_map(|&id| self.instrument_rule(id))
            .map(|rule| rule.speed_penalty.max(0) as u32);
        penalties.max().unwrap_or(0)
    }

    /// BN asks for a wielded or worn instrument. In older games the hands take
    /// weapons alone, so an instrument that is neither weapon nor clothing
    /// needs free hands there.
    fn holds(&self, item: u64) -> bool {
        let kind = self.instance(item).map(|i| i.kind);
        self.items.equipped(item)
            || kind.is_some_and(|kind| {
                self.grip_stats(kind).is_none()
                    && self.armor_stats(kind).is_none()
                    && self.weapon().is_none()
            })
    }

    /// The conditions of BN `musical_instrument_actor::use`.
    fn may_play(&self, item: u64, rule: &Instrument) -> Result<(), Words> {
        let carried = self.instance(item).is_some_and(|i| i.position.is_none());
        let name = jobs::item_name(self, item);
        if self.is_riding() {
            return Err(Words::new(
                "탑승 중에는 음악을 연주할 수 없습니다.",
                "You can't play music while mounted.",
            ));
        }
        if self.underwater() {
            return Err(Words::new(
                "물속에서는 연주할 수 없습니다.",
                "You can't play music underwater.",
            ));
        }
        let asleep = self.needs.as_ref().is_some_and(|n| n.sleeping);
        let stunned = self
            .combat_conditions()
            .contains_key(&CombatCondition::Dazed);
        if asleep || stunned || self.native_modifier_active("asthma") {
            return Err(Words::new(
                "지금은 연주할 수 없습니다.",
                "You cannot play now.",
            ));
        }
        if !carried || !self.holds(item) {
            return Err(Words::new(
                format!("{name}은(는) 들거나 입어야 연주합니다."),
                format!("You need to hold or wear {name} to play it."),
            ));
        }
        // The present speed already has the penalty of a played instrument.
        if i64::from(self.speed()) <= 25 + i64::from(rule.speed_penalty) {
            return Err(Words::new(
                format!("너무 지쳐 {name}을(를) 연주할 수 없습니다."),
                format!("You feel too weak to play your {name}."),
            ));
        }
        Ok(())
    }

    /// Start or stop playing a carried instrument, without cost as in BN.
    /// Returns whether it plays now.
    pub fn toggle_instrument(&mut self, item: u64) -> Result<bool> {
        ensure!(
            self.in_wave(gates::SM_RECREATION),
            "recreation requires current rules"
        );
        let rule = self
            .instrument_rule(item)
            .context("item is not a musical instrument")?;
        if self.playing_instrument(item) {
            self.stop_instrument(item);
            return Ok(false);
        }
        self.may_play(item, &rule).map_err(anyhow::Error::new)?;
        let state = self
            .features
            .recreation
            .get_or_insert_with(Default::default);
        state.instruments.insert(item);
        self.noise(
            self.player,
            rule.volume.clamp(0, 255) as u8,
            self.elapsed_moves,
        );
        Ok(true)
    }

    fn stop_instrument(&mut self, item: u64) {
        if let Some(state) = self.features.recreation.as_mut() {
            state.instruments.remove(&item);
            if state.instruments.is_empty() {
                self.features.recreation = None;
            }
        }
    }

    /// Switch a playing `MP3_ON` device back off, as BN `iuse::mp3_on`.
    pub fn toggle_music_player(&mut self, item: u64) -> Result<()> {
        ensure!(
            self.in_wave(gates::SM_RECREATION),
            "recreation requires current rules"
        );
        let copy = self.instance(item).context("no such music player")?;
        ensure!(copy.position.is_none(), "music player must be carried");
        let def = self
            .item_definition(copy.kind)
            .context("no such music player")?;
        ensure!(
            def.uses.values().any(|a| a.action == "MP3_ON"),
            "item has no MP3_ON action"
        );
        let off = def.revert_to.as_deref();
        let off = off
            .and_then(|id| self.map.catalog().item_kind(id))
            .context("the music player has no off state")?;
        let mut next = self.clone();
        next.switch_tool(item, false, None, None)
            .context("no such music player")?;
        next.retype(item, off);
        next.advance_fed_time(OFF_MOVES)?;
        *self = next;
        Ok(())
    }

    /// The carried music players that play now.
    fn music_players(&self) -> impl Iterator<Item = u64> + '_ {
        self.running_tools().into_iter().filter(|&id| {
            let copy = self.instance(id).filter(|i| i.position.is_none());
            let def = copy.and_then(|i| self.item_definition(i.kind));
            def.is_some_and(plays_music)
        })
    }

    /// The music of `seconds` seconds: noise and morale.
    fn play_music_sources(&mut self, seconds: u64) {
        let instruments: Vec<u64> = match &self.features.recreation {
            Some(state) => state.instruments.iter().copied().collect(),
            None => Vec::new(),
        };
        for id in instruments {
            let Some(rule) = self
                .instrument_rule(id)
                .filter(|rule| self.may_play(id, rule).is_ok())
            else {
                self.stop_instrument(id);
                continue;
            };
            self.noise(
                self.player,
                rule.volume.clamp(0, 255) as u8,
                self.elapsed_moves,
            );
            let fun = rule.fun + rule.fun_bonus * i32::from(self.perception());
            self.music_morale(fun, seconds);
        }
        if self.music_players().next().is_some() {
            self.noise(self.player, MP3_VOLUME, self.elapsed_moves);
            self.music_morale(MP3_MORALE_CAP, seconds);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, Calendar, Cell, Map, Point, Wave};

    /// Vehicle stereos call the shared `hear_music(0, STEREO_MORALE_CAP)` and
    /// cap `morale_music` at 30.
    #[test]
    fn stereo_hear_music_caps_morale_at_30() {
        let data = data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data, 5, 5, vec![floor; 25]);
        let mut w = World::new(map, Point { x: 2, y: 2 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(42);
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        w.enable_training(&crate::character::CharacterProfile::valley(
            crate::Survivor::new(data),
            0,
        ))
        .unwrap();
        w.advance_fed_time(MOVES_PER_TURN).unwrap();
        for _ in 0..40 {
            w.hear_music(0, STEREO_MORALE_CAP);
        }
        let points: i32 = w.training.as_ref().map_or(0, |t| {
            t.morale_sources()
                .into_iter()
                .filter(|s| s.kind == "morale_music")
                .map(|s| s.points)
                .sum()
        });
        assert_eq!(points, STEREO_MORALE_CAP);
    }
}
