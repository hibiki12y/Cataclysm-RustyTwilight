//! BN stores remaining turns, even for effects that started before the save.
//! Keep sight deadlines relative to import so that off-floor monsters and
//! the survivor use the same clock through floor changes and restores.
use super::World;
use crate::{Monster, ThermalPart, MOVES_PER_TURN};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Shared {
    pub(in crate::world) webbed: u8,
    blind: u16,
}

impl Shared {
    pub(super) fn read(
        &mut self,
        id: &str,
        bp: &str,
        seconds: u32,
        intensity: u16,
        permanent: bool,
    ) -> Result<bool> {
        match id {
            // The effect definition is permanent, so a current BN save omits
            // the legacy permanent flag. Its one-turn duration never ticks.
            "webbed" => {
                ensure!(
                    bp == "num_bp" && self.webbed == 0 && intensity <= 3,
                    "invalid BN webbed effect"
                );
                self.webbed = intensity as u8;
            }
            "blind" if !permanent => {
                ensure!(
                    matches!(bp, "num_bp" | "eyes")
                        && self.blind == 0
                        && seconds <= 1800
                        && intensity == 1,
                    "invalid BN blindness"
                );
                self.blind = seconds as u16;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(in crate::world) fn clear_blind(&mut self) {
        self.blind = 0;
    }

    pub(super) fn valid(self) -> bool {
        self.webbed <= 3 && self.blind <= 1800
    }
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ImportedParasites {
    pub(super) bloodworms: bool,
    pub(super) brainworms: bool,
    pub(super) paincysts: bool,
    pub(super) nausea_seconds: u16,
    pub(super) cough_suppress_seconds: u32,
}

/// Split a BN decimal into whole points and ten thousandths. A whole number
/// has no second part, so it is saved as before.
pub(super) fn decimal(value: f32) -> (i32, Option<i32>) {
    let parts = (f64::from(value) * 10_000.).round() as i32;
    let fraction = parts % 10_000;
    (parts / 10_000, (fraction != 0).then_some(fraction))
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Illness {
    pub(super) health: i32,
    /// The part below one point, in ten thousandths.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) health_fraction: Option<i32>,
    phase: u16,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) parasites: Option<ImportedParasites>,
    pub(super) foodpoison: u32,
    pub(super) tapeworm: bool,
    pub(super) timers: crate::Disease,
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct SurvivorEffects {
    /// BN records the time left when saving, even if the clock was set earlier.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) alarm_seconds: Option<u32>,
    /// A change of mount between the last stat refresh and a BN save.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) rider_change: Option<RiderChange>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) illness: Option<Illness>,
    pub(in crate::world) shared: Shared,
    invisible: u32,
    pub(in crate::world) fungus: u8,
    /// BN counts time up for this permanent effect. Old saves only knew
    /// the intensity and keep the former speed and treatment behavior.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) fungus_seconds: Option<u32>,
    pub(in crate::world) corrosion: [u8; 11],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct RiderChange {
    pub(super) at: crate::Point,
    pub(super) moves: i32,
    pub(in crate::world) fallen: bool,
}

impl SurvivorEffects {
    pub(super) fn new(healthy: f32, turn: u32, warnings: &mut BTreeSet<String>) -> Result<Self> {
        ensure!(healthy.is_finite(), "invalid BN health");
        let limited = healthy.clamp(-200., 200.);
        if limited != healthy {
            warnings.insert("Health was limited to the range of BN.".into());
        }
        let (health, health_fraction) = decimal(limited);
        Ok(Self {
            illness: Some(Illness {
                health,
                health_fraction,
                phase: (turn % 600) as u16,
                parasites: Some(ImportedParasites::default()),
                ..Default::default()
            }),
            ..Default::default()
        })
    }

    pub(super) fn read(
        &mut self,
        id: &str,
        bp: &str,
        seconds: u32,
        intensity: u16,
        permanent: bool,
        warnings: &mut BTreeSet<String>,
    ) -> Result<bool> {
        match id {
            "bloodworms" | "brainworms" | "paincysts" | "nausea" | "cough_suppress" => {
                let state = self
                    .illness
                    .as_mut()
                    .and_then(|d| d.parasites.as_mut())
                    .expect("native survivor");
                ensure!(
                    bp == "num_bp"
                        && intensity <= if id == "nausea" { 3 } else { 1 }
                        && (!permanent || !matches!(id, "nausea" | "cough_suppress")),
                    "invalid BN {id} effect"
                );
                match id {
                    "bloodworms" => state.bloodworms = true,
                    "brainworms" => state.brainworms = true,
                    "paincysts" => state.paincysts = true,
                    "nausea" => {
                        ensure!(seconds <= 900, "invalid BN nausea duration");
                        state.nausea_seconds = seconds as u16;
                    }
                    "cough_suppress" => state.cough_suppress_seconds = seconds,
                    _ => unreachable!(),
                }
            }
            "foodpoison" | "tapeworm" | "weak_antibiotic" | "antibiotic" | "strong_antibiotic"
            | "recover" => {
                ensure!(
                    bp == "num_bp"
                        && (!permanent || id == "tapeworm")
                        && intensity <= if id == "recover" { 3 } else { 1 },
                    "invalid BN {id} effect"
                );
                let illness = self.illness.as_mut().expect("native survivor");
                match id {
                    "foodpoison" => illness.foodpoison = seconds,
                    "tapeworm" => illness.tapeworm = true,
                    "recover" => illness.timers.recover_seconds = seconds,
                    "weak_antibiotic" => illness.timers.weak_antibiotic_seconds = seconds,
                    "antibiotic" => illness.timers.antibiotic_seconds = seconds,
                    "strong_antibiotic" => illness.timers.strong_antibiotic_seconds = seconds,
                    _ => unreachable!(),
                }
            }
            "invisibility" if !permanent => {
                ensure!(
                    bp == "num_bp" && self.invisible == 0 && intensity == 1,
                    "invalid BN invisibility"
                );
                self.invisible = seconds;
            }
            "fungus" => {
                ensure!(
                    bp == "num_bp" && self.fungus == 0 && intensity <= 3,
                    "invalid BN fungal infection"
                );
                self.fungus = intensity as u8;
                self.fungus_seconds = Some(seconds);
            }
            "corroding" if !permanent => {
                ensure!(seconds <= 30 && intensity <= 5, "invalid BN corrosion");
                if matches!(bp, "mouth" | "eyes" | "num_bp") {
                    return Ok(false);
                }
                let part: ThermalPart = serde_json::from_value(bp.into())?;
                self.corrosion[part as usize] = seconds as u8;
                if (seconds / 5).clamp(1, 5) != u32::from(intensity) {
                    warnings.insert("Corrosion intensity follows the remaining CRT timer.".into());
                }
            }
            _ => return self.shared.read(id, bp, seconds, intensity, permanent),
        }
        Ok(true)
    }

    pub(in crate::world) fn phase(self) -> u64 {
        self.illness.map_or(0, |d| u64::from(d.phase))
    }

    pub(super) fn valid(self, turn: u32) -> bool {
        self.shared.valid()
            && self.illness.map_or(true, |n| {
                u32::from(n.phase) == turn % if n.parasites.is_some() { 600 } else { 4 }
                    && n.parasites.map_or(true, |p| {
                        p.nausea_seconds <= 900 && p.cough_suppress_seconds <= i32::MAX as u32
                    })
                    && (-200..=200).contains(&n.health)
                    && n.health_fraction
                        .map_or(true, |f| f.unsigned_abs() < 10_000)
                    && n.foodpoison <= 86400
                    && n.timers.valid()
            })
            && self.invisible <= i32::MAX as u32
            && self.fungus <= 3
            && self.fungus_seconds.map_or(true, |n| {
                self.fungus > 0 && (1..=i32::MAX as u32).contains(&n)
            })
            && self.corrosion[ThermalPart::Mouth as usize] == 0
            && self.corrosion.iter().all(|&n| n <= 30)
    }
}

fn remaining(seconds: u32, now: u64) -> u64 {
    (u64::from(seconds) * u64::from(MOVES_PER_TURN)).saturating_sub(now)
}

impl World<'_> {
    /// Remaining imported blindness, independent of bile and spell effects.
    pub fn native_blind_moves(&self) -> u64 {
        remaining(
            self.imported_effects
                .map_or(0, |e| u32::from(e.shared.blind)),
            self.elapsed_moves,
        )
    }

    pub fn native_invisible_moves(&self) -> u64 {
        self.native_invisible_at(self.elapsed_moves)
    }

    pub(in crate::world) fn native_invisible_at(&self, now: u64) -> u64 {
        remaining(self.imported_effects.map_or(0, |e| e.invisible), now)
    }
}

impl Monster<'_> {
    /// Use the action's simulation time, which may precede the end of a wait.
    pub fn native_blind_moves(&self, now: u64) -> u64 {
        let effects = self.native.as_ref().and_then(|m| m.effects);
        remaining(effects.map_or(0, |e| u32::from(e.blind)), now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: `health_fraction = Some(i32::MIN)` fails `SurvivorEffects::valid`.
    /// Why: `i32::MIN.abs()` panics in debug and wraps negative in release.
    /// How: call `valid(0)` on an imported effect state with `i32::MIN`.
    #[test]
    fn min_i32_health_fraction_is_rejected() {
        let state = SurvivorEffects {
            illness: Some(Illness {
                health_fraction: Some(i32::MIN),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(!state.valid(0));
    }
}
