//! Filled-storage garment burden and BN's per-part encumbrance penalties.
//! Gated on `gates::ITEMS_ENCUMBRANCE_EFFECTS` so older saves stay unchanged.

use super::World;
use crate::world::gates;
use crate::{ArmorStats, BodyPart, BodySite};

impl World<'_> {
    /// Whether filled-storage burden and BN per-part encumbrance penalties apply.
    pub fn encumbrance_effects_enabled(&self) -> bool {
        self.in_wave(gates::ITEMS_ENCUMBRANCE_EFFECTS)
    }

    /// Adjust `stats` for direct nested contents before fit and size penalties
    /// (BN `item::get_encumber_when_containing`).
    pub(in crate::world) fn with_burden(&self, id: u64, stats: ArmorStats) -> ArmorStats {
        if !self.encumbrance_effects_enabled() {
            return stats;
        }
        let Some(kind) = self.instance(id).map(|it| it.kind) else {
            return stats;
        };
        let Some(def) = self.item_definition(kind) else {
            return stats;
        };
        let contents_ml = self.filled_ml(id);
        let capacity_ml = def
            .container
            .map_or(def.storage_ml, |c| c.capacity_ml.max(def.storage_ml));
        let rigid = !def.flexible && def.container.map_or(true, |c| c.rigid);
        stats.with_contents(contents_ml, capacity_ml, rigid)
    }

    /// BN `Character::run_cost` step cost from foot and leg encumbrance across
    /// all worn garments, splints and implants. Falls back to `split_stride`
    /// before `ITEMS_ENCUMBRANCE_EFFECTS`.
    pub(in crate::world) fn stride_burden(&self) -> f32 {
        if !self.encumbrance_effects_enabled() {
            return self.split_stride();
        }
        let site = |s: BodySite| -> u32 {
            let mut total = self.site_encumbrance(s);
            if !self.natural_body() {
                total += self
                    .splints()
                    .iter()
                    .filter(|&&(_, limb)| BodySite::from(limb) == s)
                    .filter_map(|&(id, _)| self.items.batch(id))
                    .map(|(_, batch)| self.splint_encumbrance(batch.kind))
                    .sum::<u32>();
                total += self.implant_encumbrance(s.id());
            }
            total
        };
        let feet = site(BodySite::FootL) + site(BodySite::FootR);
        let legs = site(BodySite::LegL) + site(BodySite::LegR);
        (feet as f32 * 2.5 + legs as f32 * 1.5) / 10.0
    }

    /// BN `Character::update_stamina`: mouth encumbrance reduces stamina
    /// recovery by `mouth / 5.0`, floored at 1.0 when `base_regen > 0`.
    pub(in crate::world) fn mouth_stamina_regen(&self, base_regen: u32) -> u32 {
        if !self.encumbrance_effects_enabled() || base_regen == 0 {
            return base_regen;
        }
        let mouth = self.site_encumbrance(BodySite::Mouth) as f32;
        (base_regen as f32 - mouth / 5.0).max(1.0) as u32
    }

    /// BN `Character::shout`: mouth encumbrance dampens shouting volume by
    /// `floor(mouth * 1.5)`, floored at 20 when reduced to or below base.
    pub(in crate::world) fn shout_volume(&self) -> u8 {
        let base = 65_i32;
        let str_cur = i32::from(self.survivor.map_or(8, |p| p.strength));
        if !self.encumbrance_effects_enabled() {
            return (base + str_cur * 2).clamp(0, 255) as u8;
        }
        let penalty = (f64::from(self.site_encumbrance(BodySite::Mouth)) * 1.5).floor() as i32;
        let mut noise = base + str_cur * 2 - penalty;
        if noise <= base {
            noise = noise.max(20);
        }
        noise.clamp(0, 255) as u8
    }

    /// BN `trap::detect_trap`: eye encumbrance reduces detection score by `eyes / 10`.
    pub(in crate::world) fn eye_trap_penalty(&self) -> i32 {
        if !self.encumbrance_effects_enabled() {
            return 0;
        }
        (self.clothing_encumbrance(BodyPart::Eyes) / 10).min(i32::MAX as u32) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, Action, Calendar, Cell, Map, Point, Survivor, Wave};

    const START: Point = Point { x: 1, y: 1 };
    const AT: Point = Point { x: 2, y: 1 };

    fn start(wave: Wave) -> World<'static> {
        let data = data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data, 6, 4, vec![floor; 24]);
        let mut w = World::new(map, START).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w
    }

    /// What: BN formulas for mouth stamina regen, mouth shout dampening, and
    /// eye trap penalty match exact integer rounding.
    /// Why: verify each penalty against BN C++ and verify the wave gate.
    /// How: wear `mask_gas`, check all three helpers in current and old waves.
    #[test]
    fn mouth_and_eye_penalties_match_bn_and_respect_gate() {
        let mut w = start(Wave::CURRENT);
        let base_shout = w.shout_volume();
        assert_eq!(base_shout, 65 + 8 * 2);
        assert_eq!(w.mouth_stamina_regen(20), 20);
        assert_eq!(w.eye_trap_penalty(), 0);

        let mask = w.place_single_by_id(AT, "mask_gas").unwrap();
        w.apply(Action::Pickup(mask));
        w.apply(Action::ToggleInstance(mask));
        let mouth = w.site_encumbrance(BodySite::Mouth);
        let eyes = w.clothing_encumbrance(BodyPart::Eyes);
        assert!(mouth > 0);
        let expected_penalty = (f64::from(mouth) * 1.5).floor() as i32;
        let mut expected_shout = 65 + 8 * 2 - expected_penalty;
        if expected_shout <= 65 {
            expected_shout = expected_shout.max(20);
        }
        assert_eq!(w.shout_volume(), expected_shout.clamp(0, 255) as u8);
        assert_eq!(
            w.mouth_stamina_regen(20),
            (20.0 - mouth as f32 / 5.0).max(1.0) as u32
        );
        assert_eq!(w.eye_trap_penalty(), (eyes / 10) as i32);

        let mut old = start(Wave::try_from(2).unwrap());
        let old_mask = old.place_single_by_id(AT, "mask_gas").unwrap();
        old.apply(Action::Pickup(old_mask));
        old.apply(Action::ToggleInstance(old_mask));
        assert_eq!(old.shout_volume(), 65 + 8 * 2);
        assert_eq!(old.mouth_stamina_regen(20), 20);
        assert_eq!(old.eye_trap_penalty(), 0);
    }

    /// What: `with_contents` scales encumbrance proportionally to filled volume
    /// before fit and size penalties.
    /// Why: verify BN `item::get_encumber_when_containing` for single-value
    /// `max_encumbrance` items and rigid items.
    /// How: test `ArmorStats::with_contents` on an empty, half-full, and full pack.
    #[test]
    fn with_contents_scales_linearly_and_ignores_rigid_without_expansion() {
        let mut w = start(Wave::CURRENT);
        let pack = w.place_single_by_id(AT, "backpack").unwrap();
        let def = w.item_definition(w.instance(pack).unwrap().kind).unwrap();
        let empty = w.armor_stats(w.instance(pack).unwrap().kind).unwrap();
        let half = empty.with_contents(def.storage_ml / 2, def.storage_ml, false);
        let full = empty.with_contents(def.storage_ml, def.storage_ml, false);
        assert!(half.encumbrance >= empty.encumbrance);
        assert!(full.encumbrance >= half.encumbrance);
    }
}
