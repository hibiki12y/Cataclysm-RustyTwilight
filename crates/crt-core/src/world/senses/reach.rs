//! How far the eyes reach at each brightness (`map::apparent_light_at` and
//! `Character::get_vision_threshold`).
use super::{Sight, SightPass, World, VIEW};
use crate::{world::gates, BodySite};

/// `LIGHT_TRANSPARENCY_OPEN_AIR`: how much of the light each square swallows.
const OPEN_AIR: f32 = 0.038_376_418;
/// `LIGHT_AMBIENT_LOW`: every square under a roof has at least this light.
const AMBIENT_LOW: f32 = 3.5;
/// `LIGHT_AMBIENT_MINIMAL`: the darkest sky.
const AMBIENT_MINIMAL: f32 = 3.7;
/// `LIGHT_AMBIENT_LIT`: colors show above this light.
const AMBIENT_LIT: f32 = 10.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::world) enum Reach {
    /// Older worlds added these squares to a range that grew with the light.
    Steps(u16),
    Eyes {
        /// The least light that the eyes make out.
        threshold: f32,
        /// The light of the sky, as the squares hold it and in full.
        sky: Option<(u8, f32)>,
    },
}

impl Reach {
    /// The light of a square holds only whole numbers. At night the rest is
    /// worth several squares of sight.
    fn brightness(sky: Option<(u8, f32)>, light: u8) -> f32 {
        match sky {
            Some((whole, full)) if whole == light => full,
            _ => f32::from(light),
        }
        .max(AMBIENT_LOW)
    }

    /// The distance within which only an obstacle hides a square.
    pub(super) fn near(self) -> u16 {
        match self {
            Self::Steps(_) => 2,
            Self::Eyes { .. } => 1,
        }
    }

    /// Whether a square with this light shows. Bad weather makes the gap longer.
    pub(super) fn covers(self, light: u8, gap: f32) -> bool {
        match self {
            Self::Steps(night) => {
                let range = (2 + u16::from(light) * (VIEW - 2) / 100)
                    .saturating_add(night)
                    .min(VIEW);
                gap <= f32::from(range)
            }
            Self::Eyes { threshold, sky } => {
                Self::brightness(sky, light) * (-OPEN_AIR * gap).exp() >= threshold
            }
        }
    }

    /// Whether the square is bright enough to show colors (`lit_level::LIT`).
    pub(super) fn colors(self, light: u8, gap: f32) -> bool {
        match self {
            Self::Steps(_) => f32::from(light) > AMBIENT_LIT,
            Self::Eyes { sky, .. } => {
                Self::brightness(sky, light) * (-OPEN_AIR * gap).exp() > AMBIENT_LIT
            }
        }
    }
}

/// `get_vision_threshold`. Light around the survivor blinds eyes that would
/// see more in the dark. Everybody sees at least the next square.
fn threshold(night: f32, around: f32) -> f32 {
    let for_range = |range: f32| AMBIENT_LOW / (range * OPEN_AIR).exp() - 0.0001;
    let dimming = 1. + (around - AMBIENT_MINIMAL) / (AMBIENT_LIT - AMBIENT_MINIMAL);
    let cap = for_range(0.) * AMBIENT_LOW / AMBIENT_MINIMAL;
    (for_range(night - 1. - 2. / 3.) * dimming).min(cap)
}

impl World<'_> {
    /// The reach of the eyes before the light around them is known.
    pub(super) fn plain_reach(&self, sight: &Sight) -> Reach {
        Reach::Steps(sight.night.floor() as u16)
    }

    pub(super) fn eye_reach(&self, pass: &SightPass) -> Reach {
        if !self.in_wave(gates::B_DARK_SIGHT) {
            return pass.reach;
        }
        let sky =
            (self.elevation() >= 0).then(|| (pass.sky, self.sky_light().max(AMBIENT_MINIMAL)));
        let around = Reach::brightness(sky, self.light_at_with(pass, pass.player));
        let bird = if self.has_mutation("BIRD_EYE") {
            1.
        } else {
            0.
        };
        let night = f32::from(self.perception()) / 3.
            - self.site_encumbrance(BodySite::Eyes) as f32 / 10.
            + pass.sight.night
            + bird;
        Reach::Eyes {
            threshold: threshold(night, around),
            sky,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(threshold: f32, sky: Option<(u8, f32)>, light: u8) -> usize {
        let eyes = Reach::Eyes { threshold, sky };
        (1..=60)
            .take_while(|&d| eyes.covers(light, d as f32))
            .count()
    }

    /// The numbers come from the formulas of BN: a survivor with perception 8
    /// in a dark room, under a new, a half and a full moon, and beside a lamp.
    #[test]
    fn darkness_leaves_the_range_of_bright_nights() {
        let eyes = |around| threshold(8. / 3., around);
        assert_eq!(range(eyes(3.5), None, 0), 1, "a dark room");
        for (moon, squares) in [(3.7_f32, 2), (5., 10), (10., 28)] {
            let sky = Some((moon as u8, moon));
            assert_eq!(range(eyes(moon), sky, moon as u8), squares, "sky {moon}");
        }
        assert_eq!(range(eyes(100.), None, 100), 60, "day");
    }

    /// Night vision helps in the dark and not in the light of a lamp, because
    /// BN raises the threshold with the light around the survivor.
    #[test]
    fn night_vision_helps_only_in_the_dark() {
        let dark = range(threshold(8. / 3. + 10., 3.5), None, 0);
        let lit = range(threshold(8. / 3. + 10., 20.), None, 0);
        assert_eq!((dark, lit), (11, 1));
    }

    /// A square far away needs more light for its colors than one nearby.
    #[test]
    fn colors_fade_with_the_distance() {
        let eyes = Reach::Eyes {
            threshold: 3.,
            sky: None,
        };
        assert!(eyes.colors(12, 1.) && !eyes.colors(12, 10.));
        assert!(!eyes.colors(10, 0.));
    }
}
