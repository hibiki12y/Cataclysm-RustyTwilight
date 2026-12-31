//! Persistent terrain, wall and furniture fungalization (`C08:fungi`).
//!
//! Matches BN `fungal_effects::spread_fungus_one_tile` and `spread_fungus`.
//! All edits go through `World::edit_site` so fungalized floors, walls and
//! furniture persist across snapshot save/restore without extra save fields.
use super::super::{gates, World};
use crate::{random::Random, Point};

/// Default BN `fungal_opt.growth` factor.
pub(in crate::world) const DEFAULT_GROWTH: u64 = 1;

impl World<'_> {
    /// True if a tile's terrain carries BN's `FUNGUS` flag.
    pub(in crate::world) fn is_fungal_terrain(&self, p: Point) -> bool {
        self.map
            .at(p)
            .is_some_and(|c| c.terrain.flags.contains("FUNGUS"))
    }

    /// BN `fungal_effects::spread_fungus_one_tile`: attempts to convert the
    /// terrain (and flammable organic furniture) of `p` into fungal variants.
    /// Returns `true` when anything on the tile changed.
    pub(in crate::world) fn fungalize_tile(
        &mut self,
        p: Point,
        growth: u64,
        rolls: &mut Random,
    ) -> bool {
        if !self.in_wave(gates::COMBAT_FUNGAL_ATTACKS) || self.settlement.is_none() {
            return false;
        }
        let Some(mut cell) = self.map.at(p) else {
            return false;
        };
        let data = self.map.catalog();
        let mut changed = false;

        if !cell.terrain.flags.contains("FUNGUS") {
            let roll = |den: u64, rng: &mut Random| rng.below(den) < growth.saturating_mul(10);
            let target = if cell.terrain.flags.contains("DIGGABLE")
                || matches!(cell.terrain.id.as_str(), "t_dirt" | "t_grass")
            {
                roll(100, rolls).then_some("t_fungus")
            } else if cell.terrain.flags.contains("FLAT") {
                let flat_allowed = !(self.in_wave(gates::FUNGUS_ADVANCED_OPTIONS)
                    && self.option_effects_enabled()
                    && self
                        .map
                        .catalog()
                        .options()
                        .bool("FUNGUS_SPREAD_ON_FLAT_TILES_ALLOWED")
                        == Some(false));
                if !flat_allowed {
                    None
                } else if cell.terrain.flags.contains("SUPPORTS_ROOF") {
                    roll(1000, rolls).then_some("t_fungus_floor_sup")
                } else {
                    roll(500, rolls).then_some("t_fungus_floor_in")
                }
            } else if cell.terrain.flags.contains("SHRUB") {
                roll(200, rolls).then_some("t_shrub_fungal")
            } else if cell.terrain.flags.contains("WALL")
                && cell.terrain.flags.contains("FLAMMABLE")
            {
                roll(5000, rolls).then_some("t_fungus_wall")
            } else if cell.terrain.flags.contains("THIN_OBSTACLE") {
                roll(150, rolls).then_some("t_fungus_mound")
            } else {
                None
            };
            if let Some(id) = target.and_then(|id| data.terrain(id)) {
                cell.terrain = id;
                changed = true;
            }
        }

        if let Some(furn) = cell.furniture {
            let flammable =
                furn.flags.contains("FLAMMABLE") || furn.flags.contains("FLAMMABLE_ASH");
            if !furn.flags.contains("FUNGUS")
                && flammable
                && rolls.below(100) < growth.saturating_mul(10)
            {
                let next = if rolls.below(2) == 0 {
                    "f_fungal_mass"
                } else {
                    "f_fungal_clump"
                };
                if let Some(def) = data.furniture(next) {
                    cell.furniture = Some(def);
                    changed = true;
                }
            }
        }

        if changed {
            self.edit_site(p, cell);
        }
        changed
    }

    /// BN `fungal_effects::spread_fungus`: converts `p` if eligible.
    pub(in crate::world) fn spread_fungus(&mut self, p: Point, rolls: &mut Random) -> bool {
        self.fungalize_tile(p, DEFAULT_GROWTH, rolls)
    }

    /// Deterministically convert a square's terrain or furniture regardless of
    /// the probabilistic roll (used by tests and guaranteed conversions).
    #[cfg(test)]
    pub(in crate::world) fn force_fungalize_tile(&mut self, p: Point) -> bool {
        if !self.in_wave(gates::COMBAT_FUNGAL_ATTACKS) || self.settlement.is_none() {
            return false;
        }
        let Some(mut cell) = self.map.at(p) else {
            return false;
        };
        let data = self.map.catalog();
        let mut changed = false;
        if let Some(next) = if cell.terrain.flags.contains("DIGGABLE")
            || matches!(cell.terrain.id.as_str(), "t_dirt" | "t_grass")
        {
            data.terrain("t_fungus")
        } else if cell.terrain.flags.contains("WALL") {
            data.terrain("t_fungus_wall")
        } else if cell.terrain.flags.contains("FLAT") {
            data.terrain("t_fungus_floor_in")
        } else if cell.terrain.flags.contains("SHRUB") {
            data.terrain("t_shrub_fungal")
        } else {
            data.terrain("t_fungus")
        } {
            if cell.terrain.id != next.id {
                cell.terrain = next;
                changed = true;
            }
        }
        if let Some(furn) = cell.furniture {
            if furn.flags.contains("FLAMMABLE") || furn.flags.contains("FLAMMABLE_ASH") {
                if let Some(def) = data.furniture("f_fungal_mass") {
                    cell.furniture = Some(def);
                    changed = true;
                }
            }
        }
        if changed {
            self.edit_site(p, cell);
        }
        changed
    }
}
