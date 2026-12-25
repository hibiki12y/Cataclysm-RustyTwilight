//! BN `action_cascade` and `explosion_funcs::resonance_cascade`.

use anyhow::Result;

use crate::{
    random::Random,
    world::{
        gates,
        lifecycle::{BirthCause, Newborn, Side},
        World,
    },
    Dose, ExplosionStats, FieldKind, Point, PulseRadii,
};

const NETHER: &str = "GROUP_NETHER";
/// The squares from the center to each side. BN leaves out the far edge.
const REACH: u16 = 8;

/// A creature out of the cascade.
pub(in crate::world) static CASCADE_BIRTH: BirthCause = BirthCause {
    name: "resonance_cascade",
    wave: gates::W_CONSOLE_ACTIONS,
    body_only: false,
    allows: |data, birth| {
        birth.maker.is_none()
            && birth.side == Side::Wild
            && data
                .groups
                .members(NETHER)
                .is_ok_and(|members| members.contains(&birth.kind.as_str()))
    },
    shape: |_, _| {},
};

impl World<'_> {
    /// A radio tower within reach, or the survivor, tears space open.
    pub(super) fn resonance_cascade(&mut self) -> Result<()> {
        let mut rng = self.lifecycle_rolls(
            self.player.x as usize,
            self.elapsed_moves,
            b"console_cascade",
        );
        let towers = self.ground_squares("t_radio_tower", self.player, 10);
        let center = match towers.len() {
            0 => self.player,
            n => towers[rng.below(n as u64) as usize],
        };
        self.glow_from(center, &mut rng)?;
        let span = |c: u16| c.saturating_sub(REACH)..c.saturating_add(REACH);
        for y in span(center.y) {
            for x in span(center.x) {
                let p = Point { x, y };
                // The dead take no more, and BN draws for each square.
                if self.hp == 0 || self.map.at(p).is_none() {
                    continue;
                }
                self.cascade_square(p, &mut rng)?;
            }
        }
        Ok(())
    }

    /// BN `effect_teleglow`, up to 100 turns less 5 for each square, times 100.
    fn glow_from(&mut self, center: Point, rng: &mut Random) -> Result<()> {
        let dx = f64::from(center.x.abs_diff(self.player.x));
        let dy = f64::from(center.y.abs_diff(self.player.y));
        let distance = (dx * dx + dy * dy).sqrt() as i64;
        let longest = 100 - 5 * distance;
        if longest <= 0 || !self.ailments_enabled() {
            return Ok(());
        }
        let shortest = (60 - 5 * distance).max(0);
        let turns = shortest + rng.below((longest - shortest) as u64 + 1) as i64;
        if turns > 0 {
            self.take_dose(Dose {
                id: "teleglow",
                part: None,
                seconds: turns as u32 * 100,
                intensity: 0,
            })?;
        }
        Ok(())
    }

    fn cascade_square(&mut self, p: Point, rng: &mut Random) -> Result<()> {
        match rng.below(81) {
            1 | 2 => {
                if self.robot_pulses_enabled() {
                    let radii = PulseRadii {
                        emp: Some(0),
                        scrambler: None,
                    };
                    self.apply_pulses(p, radii, self.elapsed_moves, false);
                }
            }
            3..=5 => self.splatter(p, rng),
            6..=10 => self.lay_anomaly(p, "tr_portal"),
            11 | 12 => self.lay_anomaly(p, "tr_goo"),
            13..=15 => self.spill_nether(p, rng)?,
            16..=18 => self.raze_square(p, rng),
            19 => {
                let damage = 1 + rng.below(10) as u16;
                // BN also lets one blast in four burn.
                let burns = rng.below(4) == 0;
                self.blast_at(p, ExplosionStats::pressure(damage, 1), self.elapsed_moves);
                if burns && self.map.standing_cost(p).is_some() {
                    self.smear(p, FieldKind::Fire, 1);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn splatter(&mut self, center: Point, rng: &mut Random) {
        for dy in 0..3 {
            for dx in 0..3 {
                let kind = match rng.below(7) {
                    0 => FieldKind::Blood,
                    1 => FieldKind::Bile,
                    2 | 3 => FieldKind::Slime,
                    4 => FieldKind::Fire,
                    _ => FieldKind::NuclearGas,
                };
                let (Some(x), Some(y)) = (
                    (center.x + dx).checked_sub(1),
                    (center.y + dy).checked_sub(1),
                ) else {
                    continue;
                };
                if rng.below(3) != 0 {
                    self.smear(Point { x, y }, kind, 3);
                }
            }
        }
    }

    /// A field, where this game has that kind and the square takes it.
    fn smear(&mut self, p: Point, kind: FieldKind, intensity: u8) {
        if self.map.standing_cost(p).is_some() {
            // A game without the rules of this field has none of it.
            let _ = self.add_field(p, kind, intensity);
        }
    }

    /// One pack of the nether group on this square and beside it.
    fn spill_nether(&mut self, p: Point, rng: &mut Random) -> Result<()> {
        if !self.lifecycle_enabled() {
            return Ok(());
        }
        let data = self.map.catalog();
        for spawn in data.groups.population(NETHER, 1, rng)? {
            let Some(def) = data.monster_definition(&spawn.id) else {
                continue;
            };
            if def.hp == 0 || p == self.player || !self.has_room_for(def, p) {
                continue;
            }
            let young = Newborn {
                kind: &spawn.id,
                maker: None,
                side: Side::Wild,
                position: p,
            };
            // A species that this game leaves out does not come.
            let _ = self.give_birth(&CASCADE_BIRTH, young);
        }
        Ok(())
    }
}
