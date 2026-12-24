//! Clothing modification install/remove, stat deltas (`get_mod_val`),
//! tailoring practice on undamaged clothes, and furniture `sew_advanced`
//! fake-tool lookup (`use_furn_fake_item`).
//! Stored in [`crate::character::NativeItemState::clothing_mods`].

use super::World;
use crate::catalog::{ClothingMod, ClothingModType};
use crate::world::gates;
use crate::Point;
use anyhow::{ensure, Context, Result};

/// Aggregated BN `clothing_mod` adjustments for one garment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModDeltas {
    pub acid: f32,
    pub fire: f32,
    pub bash: f32,
    pub cut: f32,
    pub bullet: f32,
    pub encumbrance: f32,
    pub warmth: f32,
    pub storage_ml: f32,
}

/// Outcome of attempting to install a clothing mod.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModOutcome {
    Installed,
    FailedMaterialOnly,
    FailedDamaged,
}

/// Maximum tailoring level gained by practicing on garments needing no repair.
pub const PRACTICE_TAILOR_CAP: u8 = 2;

impl World<'_> {
    /// Installed `clothing_mod` definitions on garment `id`.
    /// Empty before `gates::ITEMS_CLOTHING_MODS`.
    pub fn clothing_mods_of(&self, id: u64) -> Vec<&ClothingMod> {
        if !self.in_wave(gates::ITEMS_CLOTHING_MODS) {
            return Vec::new();
        }
        let Some(state) = self.item_state(id) else {
            return Vec::new();
        };
        let data = self.map().catalog();
        state
            .clothing_mods
            .iter()
            .filter_map(|flag| data.clothing_mod(flag))
            .collect()
    }

    /// Total BN `clothing_mod` stat adjustments for garment `id`.
    pub fn clothing_mod_stats(&self, id: u64) -> ModDeltas {
        let mut out = ModDeltas::default();
        if !self.in_wave(gates::ITEMS_CLOTHING_MODS) {
            return out;
        }
        let Some(item) = self.instance(id) else {
            return out;
        };
        let Some(def) = self.item_definition(item.kind) else {
            return out;
        };
        let Some(armor) = self.armor_stats(item.kind) else {
            return out;
        };
        let thickness = f32::from(armor.protection);
        let coverage = f32::from(armor.coverage);
        let volume_ml = def.volume_ml as f32;
        for m in self.clothing_mods_of(id) {
            out.acid += m.delta(ClothingModType::Acid, thickness, coverage, volume_ml);
            out.fire += m.delta(ClothingModType::Fire, thickness, coverage, volume_ml);
            out.bash += m.delta(ClothingModType::Bash, thickness, coverage, volume_ml);
            out.cut += m.delta(ClothingModType::Cut, thickness, coverage, volume_ml);
            out.bullet += m.delta(ClothingModType::Bullet, thickness, coverage, volume_ml);
            out.encumbrance +=
                m.delta(ClothingModType::Encumbrance, thickness, coverage, volume_ml);
            out.warmth += m.delta(ClothingModType::Warmth, thickness, coverage, volume_ml);
            out.storage_ml += m.delta(ClothingModType::Storage, thickness, coverage, volume_ml);
        }
        out
    }

    /// Whether `mod_id` can be installed onto garment `id`.
    pub fn can_install_clothing_mod(&self, id: u64, mod_id: &str) -> bool {
        if !self.in_wave(gates::ITEMS_CLOTHING_MODS) {
            return false;
        }
        let Some(item) = self.instance(id) else {
            return false;
        };
        let Some(def) = self.item_definition(item.kind) else {
            return false;
        };
        if !matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR") {
            return false;
        }
        let Some(cm) = self.map().catalog().clothing_mod(mod_id) else {
            return false;
        };
        if self
            .item_state(id)
            .is_some_and(|s| s.clothing_mods.contains(&cm.flag))
        {
            return false;
        }
        // Check carried, unequipped material item.
        self.items.batches().any(|(bid, b)| {
            b.position.is_none()
                && self.instance(bid).is_some_and(|it| !it.equipped)
                && self.item_id(b.kind) == cm.item
                && b.count > 0
        })
    }

    /// Install `mod_id` onto garment `id`, consuming the required material item.
    /// `roll` is a 0..=99 roll representing the tailoring attempt (lower is better);
    /// `skill` is the survivor's tailoring skill level.
    pub fn install_clothing_mod(
        &mut self,
        id: u64,
        mod_id: &str,
        skill: u8,
        roll: u8,
    ) -> Result<ModOutcome> {
        ensure!(
            self.in_wave(gates::ITEMS_CLOTHING_MODS),
            "clothing mods require current wave rules"
        );
        ensure!(
            self.can_install_clothing_mod(id, mod_id),
            "cannot install clothing mod {mod_id}"
        );
        let (flag, material_id) = {
            let cm = self
                .map()
                .catalog()
                .clothing_mod(mod_id)
                .context("unknown clothing mod")?;
            (cm.flag.clone(), cm.item.clone())
        };
        // Find one carried, unequipped unit of the required material.
        let mat_batch = self
            .items
            .batches()
            .find(|(bid, b)| {
                b.position.is_none()
                    && self.instance(*bid).is_some_and(|it| !it.equipped)
                    && self.item_id(b.kind) == material_id
                    && b.count > 0
            })
            .map(|(bid, _)| bid)
            .context("missing clothing mod material")?;

        // BN tailoring chance scales with skill: >= success installs; mild fail
        // wastes material only; severe fail also damages the garment.
        let success_pct = (40_u16 + u16::from(skill) * 10).min(100);
        let severe_pct = success_pct + (100 - success_pct) / 2;
        let r = u16::from(roll % 100);
        if r < success_pct {
            // Update item state before spending material so a failure stays atomic.
            self.update_item_state(id, |state| {
                state.clothing_mods.insert(flag);
            })?;
            self.spend_portion(mat_batch);
            Ok(ModOutcome::Installed)
        } else if r < severe_pct {
            self.spend_portion(mat_batch);
            Ok(ModOutcome::FailedMaterialOnly)
        } else {
            self.spend_portion(mat_batch);
            let cur = self.items.batch(id).map_or(0, |(_, b)| b.damage);
            let next = cur.saturating_add(1).min(4);
            if self.worn_armor_ids().any(|worn| worn == id) {
                self.set_armor_damage(id, next);
            } else {
                self.items.isolate(id).damage = next;
            }
            Ok(ModOutcome::FailedDamaged)
        }
    }

    /// Remove `mod_id` from garment `id`, omitting empty `NativeItemState`.
    pub fn remove_clothing_mod(&mut self, id: u64, mod_id: &str) -> Result<()> {
        ensure!(
            self.in_wave(gates::ITEMS_CLOTHING_MODS),
            "clothing mods require current wave rules"
        );
        let flag = self
            .map()
            .catalog()
            .clothing_mod(mod_id)
            .context("unknown clothing mod")?
            .flag
            .clone();
        self.update_item_state(id, |state| {
            state.clothing_mods.remove(&flag);
        })
    }

    /// Practice sewing on an undamaged garment; grants tailoring XP via
    /// [`World::practice`] up to [`PRACTICE_TAILOR_CAP`].
    pub fn practice_sewing(&mut self, id: u64) -> Result<u32> {
        ensure!(
            self.in_wave(gates::ITEMS_CLOTHING_MODS),
            "sewing practice requires current wave rules"
        );
        let (_, batch) = self.items.batch(id).context("unknown garment")?;
        ensure!(batch.damage == 0, "garment needs repair before practicing");
        Ok(self.practice("tailor", 10, PRACTICE_TAILOR_CAP))
    }

    /// Whether a furniture tile at or adjacent to `at` supplies a `sew_advanced`
    /// fake tool (`use_furn_fake_item`, e.g. a sewing machine furniture).
    pub fn furn_sew_advanced_available(&self, at: Point) -> bool {
        if !self.in_wave(gates::ITEMS_CLOTHING_MODS) {
            return false;
        }
        let tools = self.map().catalog().furniture_tools();
        crate::Direction::ALL
            .into_iter()
            .filter_map(|d| at.neighbor(d))
            .chain(std::iter::once(at))
            .any(|p| {
                self.map().at(p).and_then(|c| c.furniture).is_some_and(|f| {
                    tools.of(&f.id).any(|tool_id| {
                        self.map()
                            .catalog()
                            .item_definition(tool_id)
                            .is_some_and(|d| {
                                d.use_actions.contains("sew_advanced")
                                    || d.uses.values().any(|u| u.action == "sew_advanced")
                            })
                    })
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::sync::OnceLock;

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
                .unwrap()
        })
    }

    fn yard(wave: Option<Wave>) -> World<'static> {
        let data = data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w
    }

    /// What: all 14 shipped `clothing_mods` load cleanly from
    /// `data/json/clothing_mods.json` and `get_mod_val` matches BN scaling for
    /// thickness, coverage, and `round_up`. Why: acceptance items 1 & 2 of
    /// `items-clothing-mods`. How: load `data/json` and check counts + formulas.
    #[test]
    fn loads_all_14_clothing_mods_and_scales_like_bn() {
        let data = data();
        assert_eq!(data.clothing_mods().len(), 14);
        let leather = data.clothing_mod("leather_padded").unwrap();
        // thickness=2, coverage=80: bash=2, enc=ceil(2*2*0.8)=ceil(3.2)=4
        assert_eq!(leather.delta(ClothingModType::Bash, 2.0, 80.0, 1000.0), 2.0);
        assert_eq!(
            leather.delta(ClothingModType::Encumbrance, 2.0, 80.0, 1000.0),
            4.0
        );
        let fur = data.clothing_mod("furred").unwrap();
        // warmth=35*0.8=28, enc=1 + 4*0.8=4.2
        assert!((fur.delta(ClothingModType::Warmth, 2.0, 80.0, 1000.0) - 28.0).abs() < 0.01);
        assert!((fur.delta(ClothingModType::Encumbrance, 2.0, 80.0, 1000.0) - 4.2).abs() < 0.01);
    }

    /// What: installing and removing clothing mods persists inside
    /// `NativeItemState::clothing_mods`, omits empty state on removal, handles
    /// failed rolls (material-only and garment damage), and refuses pre-wave
    /// saves. Why: acceptance items 1, 3, 4, and 5 of `items-clothing-mods`.
    #[test]
    fn install_fail_remove_and_practice_round_trip() {
        let data = data();
        let mut w = yard(Some(Wave::CURRENT));
        let jeans = data.item_kind("jeans").unwrap();
        let leather = data.item_kind("leather").unwrap();
        let garment = w.give_starting_item(jeans).unwrap();
        w.give_starting_item(leather).unwrap();
        w.give_starting_item(leather).unwrap();
        w.give_starting_item(leather).unwrap();

        let dmg = |w: &World<'_>| w.items.batch(garment).map_or(0, |(_, b)| b.damage);
        assert!(w.can_install_clothing_mod(garment, "leather_padded"));
        // Severe failure (roll=95 at skill=0 -> success=40, mild=70) damages garment.
        assert_eq!(
            w.install_clothing_mod(garment, "leather_padded", 0, 95)
                .unwrap(),
            ModOutcome::FailedDamaged
        );
        assert!(dmg(&w) > 0);
        // Mild failure (roll=50 at skill=0) consumes material only.
        let dmg_before = dmg(&w);
        assert_eq!(
            w.install_clothing_mod(garment, "leather_padded", 0, 50)
                .unwrap(),
            ModOutcome::FailedMaterialOnly
        );
        assert_eq!(dmg(&w), dmg_before);
        // Success (roll=0) installs the mod and survives snapshot round-trip.
        assert_eq!(
            w.install_clothing_mod(garment, "leather_padded", 0, 0)
                .unwrap(),
            ModOutcome::Installed
        );
        assert_eq!(w.clothing_mods_of(garment).len(), 1);
        assert!(
            w.clothing_mod_stats(garment).bash > 0.0,
            "armor={:?} stats={:?}",
            w.armor_stats(jeans),
            w.clothing_mod_stats(garment)
        );
        let snap = w.snapshot().unwrap();
        let mut copy = yard(Some(Wave::CURRENT));
        copy.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(copy.clothing_mods_of(garment).len(), 1);

        // `restore_snapshot` must reject `clothing_mods` on earlier waves (0.209.0).
        let mut pre_wave = yard(Wave::of_release("0.209.0"));
        assert!(pre_wave
            .restore_snapshot(&snap, |_| unreachable!())
            .is_err());

        // `restore_snapshot` must reject unknown `clothing_mods` flags on current wave.
        let mut bad_json = serde_json::to_value(&snap).unwrap();
        fn corrupt_mod(value: &mut serde_json::Value) -> bool {
            match value {
                serde_json::Value::Object(map) => {
                    if let Some(mods) = map.get_mut("clothing_mods") {
                        *mods = json!(["not_a_mod"]);
                        return true;
                    }
                    map.values_mut().any(corrupt_mod)
                }
                serde_json::Value::Array(items) => items.iter_mut().any(corrupt_mod),
                _ => false,
            }
        }
        assert!(corrupt_mod(&mut bad_json));
        let bad_snap: crate::WorldSnapshot = serde_json::from_value(bad_json).unwrap();
        let mut fresh = yard(Some(Wave::CURRENT));
        assert!(fresh
            .restore_snapshot(&bad_snap, |_| unreachable!())
            .is_err());

        // Removing clears the mod and leaves empty state omitted.
        w.remove_clothing_mod(garment, "leather_padded").unwrap();
        assert!(w.clothing_mods_of(garment).is_empty());
        assert!(w.item_state(garment).is_none());

        // Validation rejects control chars, > MAX_CLOTHING_MODS, unknown flags, and earlier waves.
        let mut bad = crate::character::NativeItemState::default();
        bad.clothing_mods.insert("bad\nflag".into());
        assert!(!bad.valid());
        let mut too_many = crate::character::NativeItemState::default();
        for i in 0..=crate::character::NativeItemState::MAX_CLOTHING_MODS {
            too_many.clothing_mods.insert(format!("mod_{i}"));
        }
        assert!(!too_many.valid());
        let mut old = yard(Wave::of_release("0.209.0"));
        let old_garment = old.give_starting_item(jeans).unwrap();
        assert!(!old.can_install_clothing_mod(old_garment, "leather_padded"));
        assert!(old
            .update_item_state(old_garment, |s| {
                s.clothing_mods.insert("leather_padded".into());
            })
            .is_err());

        // Damaged garment cannot be used for sewing practice; undamaged grants XP if training enabled.
        assert!(w.practice_sewing(garment).is_err());
        let fresh = w.give_starting_item(jeans).unwrap();
        assert!(w.practice_sewing(fresh).is_ok());

        // Without furniture supplying sew_advanced, furn_sew_advanced_available is false.
        assert!(!w.furn_sew_advanced_available(Point { x: 0, y: 0 }));
    }
}
