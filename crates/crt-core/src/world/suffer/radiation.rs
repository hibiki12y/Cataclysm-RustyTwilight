//! Radiation sickness, vomiting, mutation, `RADIOGENIC` healing, stat
//! penalties, and `rad_badge` dosage tracking (`S16`, `src/suffer.cpp:
//! Character::suffer_from_radiation` / `Character::irradiate`).
//!
//! Gated strictly on [`gates::SM_RADIATION`]. Earlier waves keep the legacy
//! `exp.radiation >= 100` illness tick in `environment/physiology.rs`.
use super::Suffering;
use crate::{gates, random::Random, World};

const RAD_BADGE_KEY: &str = "rad_badge_dose";
const MAX_RAD: u16 = 2000;

/// BN `effects.json: irradiated` attribute and speed penalties derived from
/// `rad.min(2000) / 10`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RadiationStatMods {
    pub speed: i32,
    pub strength: i32,
    pub dexterity: i32,
    pub intelligence: i32,
    pub perception: i32,
}

/// BN `src/item.cpp: rad_badge_color`.
pub fn rad_badge_color(rad: u32) -> &'static str {
    match rad {
        0 => "green",
        1..=30 => "blue",
        31..=60 => "yellow",
        61..=120 => "orange",
        121..=240 => "red",
        _ => "black",
    }
}

/// Every 10 minutes above 200 rad: `x_in_y(rad, 1000)` hurts every body part
/// by 1 and reduces radiation by 5.
pub(super) const DAMAGE: Suffering = Suffering {
    name: "radiation_damage",
    wave: gates::SM_RADIATION,
    applies: |w| w.radiation_enabled() && w.current_radiation() > 200,
    act: |w, second, mut rng| {
        if second % 600 != 0 {
            return;
        }
        let rad = w.current_radiation();
        if rad > 200 && rng.below(1000) < u64::from(rad) {
            if w.injuries.is_some() {
                w.hurt_all(1);
            }
            w.reduce_radiation(5);
        }
    },
};

/// Every 15 minutes: clamp radiation to 2000, roll radiation mutation
/// (`rng(100, 10000) < rad`, -50 rad), or vomit (`rad > 50 && rng(1, 3000) <
/// rad`, -1 rad).
pub(super) const SICKNESS: Suffering = Suffering {
    name: "radiation_sickness",
    wave: gates::SM_RADIATION,
    applies: |w| w.radiation_enabled() && w.current_radiation() > 50,
    act: |w, second, mut rng| {
        if second % 900 != 0 {
            return;
        }
        let rad = w.current_radiation().min(MAX_RAD);
        if let Some(e) = w.environment.as_mut() {
            e.exposure.radiation = rad;
        }
        if 100 + rng.below(9901) < u64::from(rad) {
            // Radiation mutation roller is deferred to a follow-up (todo.md S16);
            // avoid silently spending 50 rad without mutating.
        } else if rad > 50 && 1 + rng.below(3000) < u64::from(rad) {
            let sleeping = w.needs.as_ref().is_some_and(|n| n.sleeping);
            let calories = w.needs.as_ref().is_some_and(|n| n.stomach_kcal > 0);
            if calories || !sleeping {
                if let Some(n) = w.needs.as_mut() {
                    n.vomit();
                }
                w.vomit_drugs();
                w.reduce_radiation(1);
            }
        }
    },
};

/// Every 30 minutes with `RADIOGENIC`: `x_in_y(rad, 200)` heals every main
/// body part by 1 HP and spends 5 rad (unless naturally radioactive).
pub(super) const RADIOGENIC: Suffering = Suffering {
    name: "radiation_radiogenic",
    wave: gates::SM_RADIATION,
    applies: |w| {
        w.radiation_enabled()
            && w.current_radiation() > 0
            && w.mutations().any(|m| m.id == "RADIOGENIC")
    },
    act: |w, second, mut rng| {
        if second % 1800 != 0 {
            return;
        }
        let rad = w.current_radiation();
        if rad > 0 && rng.below(200) < u64::from(rad) {
            if w.injuries.is_some() {
                w.heal_parts(1, false);
            }
            if w.emitter() == 0 {
                w.reduce_radiation(5);
            }
        }
    },
};

impl World<'_> {
    /// Current accumulated radiation dose on the survivor.
    pub fn current_radiation(&self) -> u16 {
        self.environment
            .as_ref()
            .map_or(0, |e| e.exposure.radiation)
    }

    /// Stat and speed penalties from BN's `irradiated` effect
    /// (`data/json/effects.json`). Zero when gated off.
    pub fn radiation_stat_mods(&self) -> RadiationStatMods {
        if !self.in_wave(gates::SM_RADIATION) {
            return RadiationStatMods::default();
        }
        let intensity = f64::from(self.current_radiation().min(MAX_RAD) / 10);
        RadiationStatMods {
            speed: (-0.2 * intensity) as i32,
            strength: (-0.125 * intensity) as i32,
            dexterity: (-0.09 * intensity) as i32,
            intelligence: (-0.1 * intensity) as i32,
            perception: (-0.083 * intensity) as i32,
        }
    }

    /// Saved cumulative dosage on a `rad_badge` item, if any.
    pub fn radiation_badge_dose(&self, id: u64) -> Option<u32> {
        let item = self.instance(id)?;
        if self.item_id(item.kind) != "rad_badge" {
            return None;
        }
        Some(self.recorded_dose(id))
    }

    /// The dose that the badge counted here, or else the one it had in the BN
    /// save.
    fn recorded_dose(&self, id: u64) -> u32 {
        self.item_state(id).map_or(0, |s| {
            let counted = s.vars.get(RAD_BADGE_KEY);
            let counted = counted.and_then(|v| v.parse::<u32>().ok());
            counted.unwrap_or(s.irradiation)
        })
    }

    /// BN color label for a `rad_badge` item (`green`/`blue`/`yellow`/
    /// `orange`/`red`/`black`).
    pub fn radiation_badge_color(&self, id: u64) -> Option<&'static str> {
        self.radiation_badge_dose(id).map(rad_badge_color)
    }

    /// Record radiation dose on every carried/worn `rad_badge` item using the
    /// caller's exposure RNG (`max` is BN's `rads_max` after shielding/iodine).
    pub(in crate::world) fn record_rad_badges(&mut self, max: u64, rng: &mut Random) {
        if !self.in_wave(gates::SM_RADIATION) || max == 0 {
            return;
        }
        let badges: Vec<u64> = self
            .instances()
            .filter(|it| it.position.is_none() && self.item_id(it.kind) == "rad_badge")
            .map(|it| it.id)
            .collect();
        for id in badges {
            let delta = rng.below(max + 1) as u32;
            if delta == 0 {
                continue;
            }
            let next = self.recorded_dose(id).saturating_add(delta);
            let _ = self.update_item_state(id, |s| {
                s.vars.insert(RAD_BADGE_KEY.to_owned(), next.to_string());
            });
        }
    }
}
