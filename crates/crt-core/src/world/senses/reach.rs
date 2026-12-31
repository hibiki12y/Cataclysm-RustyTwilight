//! How far the eyes reach at each brightness (`map::apparent_light_at` and
//! `Character::get_vision_threshold`).
use super::{daylight::OPEN_AIR, Sight, SightPass, World, VIEW};
use crate::{world::gates, BodySite};

/// `LIGHT_AMBIENT_LOW`: every square under a roof has at least this light.
const AMBIENT_LOW: f32 = 3.5;
/// `LIGHT_AMBIENT_MINIMAL`: the darkest sky.
pub(super) const AMBIENT_MINIMAL: f32 = 3.7;
/// `LIGHT_AMBIENT_LIT`: colors show above this light.
pub(super) const AMBIENT_LIT: f32 = 10.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::world) enum Reach {
    /// Older worlds added these squares to a range that grew with the light.
    Steps(u16),
    Eyes {
        /// The least light that the eyes make out.
        threshold: f32,
        /// The light of the sky, as the squares hold it and in full.
        sky: Option<(u8, f32)>,
        /// How long a square is for the haze, see `haze`.
        haze: f32,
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

    /// Whether enough light is left behind this much air. Most squares are far
    /// brighter or darker than `least`, and those need no exponential.
    fn passes(light: f32, haze: f32, gap: f32, least: f32) -> bool {
        let air = OPEN_AIR * haze * gap;
        // e^x < 1 / (1 - x) and e^x > 1 + x for the x in question.
        light >= least * (1. + air)
            && (light * (1. - air) >= least || light * (-air).exp() >= least)
    }

    /// The distance within which only an obstacle hides a square.
    pub(super) fn near(self) -> u16 {
        match self {
            Self::Steps(_) => 2,
            Self::Eyes { .. } => 1,
        }
    }

    /// `visibility_scale_factor`: how much air counts for these eyes.
    pub(super) fn bend(self) -> f32 {
        match self {
            Self::Steps(_) => 1.,
            Self::Eyes { haze, .. } => haze,
        }
    }

    /// Whether the eyes make out a square that looks this bright.
    pub(super) fn makes_out(self, apparent: f32) -> bool {
        matches!(self, Self::Eyes { threshold, .. } if apparent >= threshold)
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
            Self::Eyes {
                threshold,
                sky,
                haze,
            } => Self::passes(Self::brightness(sky, light), haze, gap, threshold),
        }
    }

    /// Whether a square with this floating-point light shows, avoiding integer truncation.
    pub(super) fn covers_float(self, light: f32, gap: f32) -> bool {
        match self {
            Self::Steps(_) => self.covers(super::radiance::whole(light), gap),
            Self::Eyes {
                threshold, haze, ..
            } => Self::passes(light.max(AMBIENT_LOW), haze, gap, threshold),
        }
    }

    /// Whether the square is bright enough to show colors (`lit_level::LIT`).
    pub(super) fn colors(self, light: u8, gap: f32) -> bool {
        match self {
            Self::Steps(_) => f32::from(light) > AMBIENT_LIT,
            Self::Eyes { sky, haze, .. } => {
                Self::brightness(sky, light) * (-OPEN_AIR * haze * gap).exp() > AMBIENT_LIT
            }
        }
    }
}

/// `visibility_scale_factor`: air dims the view over 84 squares rather than 60,
/// a little less for dull eyes. The options have their defaults here.
pub(super) fn haze(perception: u8) -> f32 {
    60. / (84. + (f32::from(perception) - 10.).min(0.) / 6.)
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
        let around = match &pass.light {
            Some(map) => map.at([pass.player.x, pass.player.y].map(i32::from)),
            None => Reach::brightness(sky, self.light_at_with(pass, pass.player)),
        };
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
            haze: haze(self.perception()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(threshold: f32, sky: Option<(u8, f32)>, light: u8) -> usize {
        let eyes = Reach::Eyes {
            threshold,
            sky,
            haze: haze(8),
        };
        (1..=60)
            .take_while(|&d| eyes.covers(light, d as f32))
            .count()
    }

    /// The numbers come from the formulas of BN: a survivor with perception 8
    /// in a dark room, under a new, a half and a full moon, and beside a lamp.
    #[test]
    fn darkness_leaves_the_range_of_bright_nights() {
        let eyes = |around| threshold(8. / 3., around);
        assert_eq!(range(eyes(3.5), None, 0), 2, "a dark room");
        for (moon, squares) in [(3.7_f32, 4), (5., 14), (10., 40)] {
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
        assert_eq!((dark, lit), (16, 2));
    }

    /// A weak lamp must not make a room as bright as the open ground. Its light
    /// eight squares away has the same whole number as a sky without a moon. The
    /// survivor sees two squares, as in a room without the lamp, and the lamp.
    #[test]
    fn a_weak_lamp_does_not_open_the_roof() {
        let data = crate::catalog::checkout::data();
        let mut cells = vec![
            crate::map::Cell {
                terrain: data.terrain("t_floor").unwrap(),
                furniture: None,
            };
            21 * 21
        ];
        cells[10 * 21 + 12].furniture = data.furniture("f_glowingbulb");
        let at = |x| crate::Point { x, y: 10 };
        let map = crate::Map::from_cells(data, 21, 21, cells);
        let mut w = World::new(map, at(1)).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.enable_senses(crate::Calendar::new(0, 0, 30).unwrap())
            .unwrap();
        assert_eq!(w.ambient_light(), 1);
        let seen: Vec<_> = (2..=6).filter(|&x| w.can_see(at(x))).collect();
        assert_eq!(seen, [2, 3]);
        assert!(w.can_see(at(12)));
    }

    /// A flashlight on open ground at midnight shows 21 squares, as in BN
    /// 4852a1b25e. The survivor's own light dulls the eyes, so the last lit
    /// squares stay dark. Older worlds showed the twelve lit squares.
    #[test]
    fn a_flashlight_shows_the_squares_of_bright_nights() {
        let data = crate::catalog::checkout::data();
        let ground = crate::map::Cell {
            terrain: data.terrain("t_pavement").unwrap(),
            furniture: None,
        };
        let at = |x| crate::Point { x, y: 0 };
        let shown = |wave| {
            let map = crate::Map::from_cells(data, 40, 1, vec![ground; 40]);
            let mut w = World::new(map, at(0)).unwrap();
            w.enable_wave(wave).unwrap();
            w.enable_senses(crate::Calendar::new(0, 0, 30).unwrap())
                .unwrap();
            w.senses.as_mut().unwrap().light_on = true;
            (1..40).take_while(|&x| w.can_see(at(x))).count()
        };
        assert_eq!(shown(crate::Wave::CURRENT), 21);
        assert!(shown(crate::Wave::of_release("0.209.0").unwrap()) <= 12);
    }

    /// A square far away needs more light for its colors than one nearby.
    #[test]
    fn colors_fade_with_the_distance() {
        let eyes = Reach::Eyes {
            threshold: 3.,
            sky: None,
            haze: 1.,
        };
        assert!(eyes.colors(12, 1.) && !eyes.colors(12, 10.));
        assert!(!eyes.colors(10, 0.));
    }
}
