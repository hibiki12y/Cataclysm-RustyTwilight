//! What the survivor sees of a blast, for its animation: BN
//! `ExplosionProcess` draws fragments, fire and smoke square by square, and
//! `draw_explosion` widens the ring of a pulse. This changes no rule and is
//! not saved, like the other news of an action.

use super::{damage::fire_level, Blast};
use crate::{Item, Point, PulseRadii, World};

/// Blasts that one action keeps. A chain can hold two thousand.
const BLASTS: usize = 40;
/// Squares of all blasts of one action.
const SQUARES: usize = 6000;
/// Light of the fire in the middle, which shows the squares around it.
const GLOW: u16 = 200;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlastKind {
    Fire,
    Emp,
    Scrambler,
    /// The white ring of a flashbang.
    Flash,
}

/// One blast as the survivor saw it. Squares out of sight are absent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlastSight {
    /// The middle, or the nearest square in sight if the middle is hidden.
    pub center: Point,
    pub kind: BlastKind,
    pub radius: u16,
    /// How far fragments flew. They fly before the fire spreads.
    pub fragment_range: u16,
    /// Intensity of the flames, 1 to 3.
    pub flames: u8,
    /// Squares that the pressure or the pulse reached, the nearest first.
    pub squares: Vec<Point>,
    /// Squares that fragments reached, the nearest first.
    pub fragments: Vec<Point>,
}

/// What a bomb lets the survivor hear, as BN describes its sounds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BombSound {
    /// The burning fuse of this item type.
    Tick(Item),
    /// A blast of this loudness in decibels.
    Blast(u8),
    Flash,
}

/// A sound of a bomb that reached the ears of the survivor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BombCry {
    pub at: Point,
    pub sound: BombSound,
    /// The survivor saw the square, so BN names no direction.
    pub seen: bool,
}

impl World<'_> {
    /// What the bombs of the last action let the survivor hear, in order.
    pub fn bomb_cries(&self) -> &[BombCry] {
        &self.bomb_cries
    }

    /// Make the noise of a bomb and remember it if the survivor hears it.
    pub(in crate::world) fn bomb_noise(
        &mut self,
        at: Point,
        volume: u8,
        now: u64,
        sound: BombSound,
    ) {
        self.noise(at, volume, now);
        if self.zones.edge.is_some() || self.is_deaf() || self.bomb_cries.len() >= BLASTS {
            return;
        }
        let heard = self.noise_volume_from(at, self.player, volume, now);
        let cry = BombCry {
            at,
            sound,
            seen: self.can_see(at),
        };
        if heard > 0 && !self.bomb_cries.contains(&cry) {
            self.bomb_cries.push(cry);
        }
    }

    /// The blasts of the last action that the survivor saw, in their order.
    pub fn blast_sights(&self) -> &[BlastSight] {
        &self.blast_sights
    }

    /// Remember a blast before it changes the square. The player's client
    /// shows it after the action.
    pub(super) fn see_blast(&mut self, blast: &Blast) {
        let stats = blast.stats;
        // A blast at the border is seen from the other map.
        if self.zones.edge.is_some() || stats.damage == 0 && stats.fragment_damage == 0 {
            return;
        }
        let radius = if stats.damage > 0 { stats.radius } else { 0 };
        let fragments = if stats.fragment_damage > 0 {
            stats.fragment_range
        } else {
            0
        };
        let sight = BlastSight {
            center: blast.center,
            kind: BlastKind::Fire,
            radius,
            fragment_range: fragments,
            flames: fire_level(stats.damage),
            squares: Vec::new(),
            fragments: Vec::new(),
        };
        self.keep_blast_sight(sight);
    }

    /// The rings that BN draws around an EMP or a scrambler.
    pub(in crate::world) fn see_pulses(&mut self, center: Point, radii: PulseRadii) {
        let rings = [
            (BlastKind::Scrambler, radii.scrambler),
            (BlastKind::Emp, radii.emp),
        ];
        for (kind, radius) in rings {
            self.see_ring(center, kind, radius.unwrap_or(0));
        }
    }

    /// BN `draw_explosion`, for which the survivor must see the center.
    pub(in crate::world) fn see_ring(&mut self, center: Point, kind: BlastKind, radius: u16) {
        if self.zones.edge.is_some() || radius == 0 || !self.can_see(center) {
            return;
        }
        self.keep_blast_sight(BlastSight {
            center,
            kind,
            radius,
            fragment_range: 0,
            flames: 0,
            squares: Vec::new(),
            fragments: Vec::new(),
        });
    }

    fn keep_blast_sight(&mut self, mut sight: BlastSight) {
        let kept: usize = self
            .blast_sights
            .iter()
            .map(|it| it.squares.len() + it.fragments.len())
            .sum();
        let mut room = SQUARES.saturating_sub(kept);
        // BN also draws what goes off after the blast that killed.
        if self.blast_sights.len() >= BLASTS {
            return;
        }
        let pass = if sight.kind == BlastKind::Fire {
            self.sight_beside_fire(sight.center, GLOW)
        } else {
            self.sight_pass()
        };
        let mut seen = |radius: u16| {
            let mut squares: Vec<_> = self
                .nearby_squares(sight.center, radius)
                .filter_map(|p| Some((self.exposed(sight.center, p, radius)?, p)))
                .filter(|&(_, p)| self.can_see_with(&pass, p))
                .collect();
            squares.sort_unstable_by_key(|&(d, p)| (d, p.y, p.x));
            squares.truncate(room);
            room -= squares.len();
            squares.into_iter().map(|(_, p)| p).collect()
        };
        if sight.radius > 0 {
            sight.squares = seen(sight.radius);
        }
        if sight.fragment_range > 0 {
            sight.fragments = seen(sight.fragment_range);
        }
        // The clients get this square, so it must not tell of a hidden middle.
        if let Some(&nearest) = sight.squares.first().or(sight.fragments.first()) {
            sight.center = nearest;
            self.blast_sights.push(sight);
        }
    }
}
