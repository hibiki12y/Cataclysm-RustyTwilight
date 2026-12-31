//! Decides which sound cues the survivor heard for each recorded action and
//! gates playback by monotonically increasing action number so language
//! switches, saves, paging, and initial snapshots never replay stale audio.

use crt_core::{BlastKind, BombSound, Outcome, Point};
use serde::Serialize;

use crate::{controls::Session, view::scene::MapWindow};

/// Maximum audible range in tiles for linear distance attenuation.
const MAX_RANGE: u32 = 60;

/// One sound cue emitted by a game action after distance and deafness scaling.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SoundCue {
    pub id: String,
    pub variant: String,
    /// Effective volume `0..=100` after attenuation and deafness.
    pub volume: u8,
}

/// One blast of the action on the squares that the survivor saw, in the
/// coordinates of the scene. A square is `[x, y]`, the nearest come first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Flare {
    pub kind: &'static str,
    pub at: [u16; 2],
    pub radius: u16,
    #[serde(skip_serializing_if = "is_zero")]
    pub shards: u16,
    #[serde(skip_serializing_if = "is_zero")]
    pub level: u16,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub squares: Vec<[u16; 2]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hits: Vec<[u16; 2]>,
}

fn is_zero(n: &u16) -> bool {
    *n == 0
}

fn flares(game: &Session) -> Vec<Flare> {
    let shift = MapWindow::for_mission(&game.mission).map_or(0, |window| window.padding);
    let square = |p: Point| [p.x + shift, p.y + shift];
    let squares = |all: &[Point]| all.iter().copied().map(square).collect();
    let sights = game.mission.world.blast_sights().iter();
    sights
        .map(|blast| Flare {
            kind: match blast.kind {
                BlastKind::Fire => "fire",
                BlastKind::Emp => "emp",
                BlastKind::Scrambler => "scrambler",
                BlastKind::Flash => "flash",
            },
            at: square(blast.center),
            radius: blast.radius,
            shards: blast.fragment_range,
            level: u16::from(blast.flames),
            squares: squares(&blast.squares),
            hits: squares(&blast.fragments),
        })
        .collect()
}

/// The cues heard during `action`. Front ends play `sounds` only when
/// `action` is strictly greater than the last action they played.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Heard {
    pub action: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<SoundCue>,
    /// What the survivor saw of the blasts of `action`, shown once like the
    /// sounds.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blasts: Vec<Flare>,
}

/// Linear distance attenuation with complete muting when deaf.
pub(crate) fn volume_at_distance(base: u8, distance: u32, deaf: bool) -> u8 {
    if deaf || distance >= MAX_RANGE {
        return 0;
    }
    let scaled = u32::from(base) * (MAX_RANGE - distance) / MAX_RANGE;
    scaled.min(100) as u8
}

fn push_cue(out: &mut Vec<SoundCue>, id: &str, variant: &str, base: u8, dist: u32, deaf: bool) {
    let volume = volume_at_distance(base, dist, deaf);
    if volume > 0 {
        out.push(SoundCue {
            id: id.to_owned(),
            variant: variant.to_owned(),
            volume,
        });
    }
}

/// Compute the sound cues heard by the survivor for the current state of `game`.
pub(crate) fn heard_for(game: &Session) -> Heard {
    let action = game.action_number();
    let world = &game.mission.world;
    let deaf = world.is_deaf();
    let mut sounds = Vec::new();
    // The front ends play the first few cues only.
    for cry in world.bomb_cries() {
        let (id, variant, base) = match cry.sound {
            BombSound::Blast(180..) => ("explosion", "huge", 100),
            BombSound::Blast(120..) => ("explosion", "default", 100),
            BombSound::Blast(_) => ("explosion", "small", 80),
            BombSound::Flash => ("misc", "flashbang", 100),
            BombSound::Tick(_) => ("misc", "bomb_ticking", 45),
        };
        let here = world.player();
        let dist = cry.at.x.abs_diff(here.x).max(cry.at.y.abs_diff(here.y));
        push_cue(&mut sounds, id, variant, base, u32::from(dist) / 2, false);
    }
    // A throw is silent, and a blast has no path and its own sound above.
    let shot = world.ranged_report();
    if let Some(ranged) = shot.filter(|it| it.thrown.is_none() && !it.path.is_empty()) {
        let dist = u32::from(ranged.target.x.abs_diff(world.player().x))
            .max(u32::from(ranged.target.y.abs_diff(world.player().y)));
        push_cue(&mut sounds, "fire_gun", "default", 100, dist / 2, deaf);
    }
    if world.combat_report().is_some() {
        push_cue(&mut sounds, "melee_hit_flesh", "default", 80, 0, deaf);
    }
    if world.damage_taken() > 0 {
        push_cue(&mut sounds, "deal_damage", "hurt_s", 85, 0, deaf);
    }
    if let Some((Outcome::Moved, _)) = game.mission.last {
        push_cue(&mut sounds, "pl_footstep", "default", 45, 0, deaf);
    }
    if world.storm_report().is_some_and(|s| s.thunder.is_some()) {
        push_cue(&mut sounds, "environment", "thunder_near", 90, 0, deaf);
    } else if let Some(weather) = world.weather() {
        if weather.precipitation >= 2 {
            let base = if weather.precipitation >= 4 { 40 } else { 25 };
            push_cue(&mut sounds, "environment", "rain", base, 0, deaf);
        }
    }
    if world
        .boarded_vehicle()
        .is_some_and(|v| world.lead_deck(v).engine_on)
    {
        push_cue(
            &mut sounds,
            "engine_working_internal",
            "default",
            55,
            0,
            deaf,
        );
    }
    Heard {
        action,
        sounds,
        blasts: flares(game),
    }
}

/// Tracks the last action number for which a front end played sounds.
/// Returns nothing for the very first snapshot and for any snapshot whose
/// action number has not strictly increased.
#[cfg(any(test, feature = "graphics"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SoundCursor {
    seen: Option<u64>,
}

#[cfg(any(test, feature = "graphics"))]
impl SoundCursor {
    pub fn take<'a>(&mut self, heard: &'a Heard) -> &'a [SoundCue] {
        match self.seen {
            None => {
                self.seen = Some(heard.action);
                &[]
            }
            Some(last) if heard.action > last => {
                self.seen = Some(heard.action);
                &heard.sounds
            }
            Some(_) => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies distance attenuation falls to zero at MAX_RANGE and deafness
    /// silences every cue.
    #[test]
    fn volume_attenuates_with_distance_and_deafness() {
        assert_eq!(volume_at_distance(100, 0, false), 100);
        assert_eq!(volume_at_distance(100, 30, false), 50);
        assert_eq!(volume_at_distance(100, 60, false), 0);
        assert_eq!(volume_at_distance(100, 120, false), 0);
        assert_eq!(volume_at_distance(100, 0, true), 0);
    }

    /// Verifies SoundCursor plays nothing on the first snapshot, ignores
    /// repeated action numbers (language switch, save, paging), and plays
    /// again only when a newer action arrives.
    #[test]
    fn cursor_skips_first_and_repeated_actions() {
        let mut cursor = SoundCursor::default();
        let shot = Heard {
            action: 7,
            sounds: vec![SoundCue {
                id: "fire_gun".into(),
                variant: "default".into(),
                volume: 95,
            }],
            blasts: Vec::new(),
        };
        // First snapshot (even with sounds) plays nothing.
        assert!(cursor.take(&shot).is_empty());
        // Same action (language switch, save, list page) plays nothing.
        assert!(cursor.take(&shot).is_empty());
        // Earlier action (e.g. reload of older save) plays nothing.
        let older = Heard {
            action: 5,
            ..shot.clone()
        };
        assert!(cursor.take(&older).is_empty());
        // Firing the same gun again increments action -> plays once.
        let shot_again = Heard { action: 8, ..shot };
        assert_eq!(cursor.take(&shot_again).len(), 1);
        assert!(cursor.take(&shot_again).is_empty());
    }
}
