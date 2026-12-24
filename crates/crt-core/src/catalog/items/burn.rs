//! What fire does to items. This is the only place that reads the `burn_data`
//! and `burn_products` of a material and the flammability of an item.
//!
//! The numbers follow `item::simulate_burn`, `item::burn`, `item::flammable`
//! and `create_burnproducts`. Keep the `f32` of BN and round nowhere: a
//! fraction that its noise leaves makes BN draw.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;

use crate::{catalog::weapon::volume_ml, fingerprint::Fingerprint, Catalog, FieldKind, Item};

use super::ItemDefinition;

/// BN `units::legacy_volume_factor` in millilitres.
const LEGACY_VOLUME_ML: u64 = 250;

/// What one intensity of fire does to a material. BN also reads `smoke`, but
/// never uses the sum.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Heat {
    immune: bool,
    volume_ml: u64,
    fuel: f32,
    burn: f32,
}

impl Heat {
    fn read(v: &Value) -> Self {
        let number = |key: &str| v[key].as_f64().unwrap_or(0.) as f32;
        Self {
            immune: v["immune"].as_bool().unwrap_or(false),
            volume_ml: volume_ml(&v["volume_per_turn"])
                .and_then(|n| u64::try_from(n).ok())
                .unwrap_or(0),
            fuel: number("fuel"),
            burn: number("burn"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Burn {
    heats: Vec<Heat>,
    products: Vec<(String, f32)>,
    fire_resist: i64,
}

impl Burn {
    /// `material_type::burn_data`: entry min(intensity, size) - 1.
    fn at(&self, intensity: u8) -> Heat {
        let last = self.heats.len().saturating_sub(1);
        let index = usize::from(intensity.max(1) - 1).min(last);
        self.heats.get(index).copied().unwrap_or_default()
    }
}

struct Edit {
    heats: Vec<Heat>,
    products: Option<Vec<(String, f32)>>,
    fire_resist: Option<i64>,
}

impl Edit {
    fn read(record: &Value) -> Self {
        let rows = |key: &str| record[key].as_array().into_iter().flatten();
        Self {
            heats: rows("burn_data").map(Heat::read).collect(),
            products: record.get("burn_products").map(|_| {
                rows("burn_products")
                    .filter_map(|row| Some((row[0].as_str()?.to_owned(), row[1].as_f64()? as f32)))
                    .collect()
            }),
            fire_resist: record["fire_resist"].as_i64(),
        }
    }

    /// A child appends its `burn_data` to the list of its parent.
    fn apply(self, mut base: Burn) -> Burn {
        base.fire_resist = self.fire_resist.unwrap_or(base.fire_resist);
        base.heats.extend(self.heats);
        base.products = self.products.unwrap_or(base.products);
        if base.heats.is_empty() {
            let burn = if base.fire_resist <= 0 { 1. } else { 0. };
            base.heats.push(Heat {
                burn,
                ..Heat::default()
            });
        }
        base
    }
}

/// The burn data of every material, in load order.
#[derive(Default)]
pub(in crate::catalog) struct Sources {
    values: BTreeMap<String, Burn>,
    deferred: Vec<(String, String, Edit)>,
}

impl Sources {
    pub(in crate::catalog) fn add(&mut self, record: &Value) {
        let id = record.get("id").or_else(|| record.get("abstract"));
        let Some(id) = id.and_then(Value::as_str) else {
            return; // `Materials::add` reports the fault.
        };
        let edit = Edit::read(record);
        match record.get("copy-from").and_then(Value::as_str) {
            Some(parent) => self.copy(id.to_owned(), parent.to_owned(), edit),
            None => {
                self.values
                    .insert(id.to_owned(), edit.apply(Burn::default()));
            }
        }
    }

    // As for `Materials`, a child takes the value that the parent has now.
    fn copy(&mut self, id: String, parent: String, edit: Edit) {
        match self.values.get(&parent) {
            Some(base) => {
                let child = edit.apply(base.clone());
                self.values.insert(id, child);
            }
            None => self.deferred.push((id, parent, edit)),
        }
    }

    /// Missing parents and cycles are errors of `Materials::resolve`.
    pub(super) fn resolve(mut self) -> Burns {
        while !self.deferred.is_empty() {
            let pending = std::mem::take(&mut self.deferred);
            let count = pending.len();
            for (id, parent, edit) in pending {
                self.copy(id, parent, edit);
            }
            if self.deferred.len() == count {
                break;
            }
        }
        Burns(self.values)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Burns(BTreeMap<String, Burn>);

/// One second of fire for one stack, before any roll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Scorch {
    /// Without the factor `stack` when the liquid smothers.
    pub fuel: f32,
    pub burn: f32,
    /// The stack size of a type that counts by charges, else one.
    pub stack: f32,
    /// A liquid that hardly burns takes a whole number of this range off.
    pub smothers: Option<[u32; 2]>,
}

/// `item::base_volume`: one charge of a type that counts by charges.
fn base_volume(def: &ItemDefinition) -> u64 {
    if def.count_by_charges {
        def.volume_for(1)
    } else {
        def.volume_ml.max(0) as u64
    }
}

impl Catalog {
    /// `item::simulate_burn`.
    pub(crate) fn scorch(&self, def: &ItemDefinition, intensity: u8, contained: bool) -> Scorch {
        let stack = if def.count_by_charges {
            def.stack_size as f32
        } else {
            1.
        };
        let materials = def.materials.iter();
        self.simulate_burn(
            materials,
            base_volume(def),
            def.liquid,
            stack,
            intensity,
            contained,
        )
    }

    /// The same for the body of a monster, which is one item.
    pub(crate) fn scorch_body(
        &self,
        def: &crate::MonsterDefinition,
        intensity: u8,
        contained: bool,
    ) -> Scorch {
        let materials = def.traits.matter.all.iter();
        self.simulate_burn(
            materials,
            def.volume_ml,
            def.liquid,
            1.,
            intensity,
            contained,
        )
    }

    fn simulate_burn<'m>(
        &self,
        materials: impl ExactSizeIterator<Item = &'m String>,
        volume: u64,
        liquid: bool,
        stack: f32,
        intensity: u8,
        contained: bool,
    ) -> Scorch {
        let count = materials.len();
        let litres = volume as f64 / 1000.;
        let level = if contained { 3 } else { intensity };
        let (mut fuel, mut burn) = (0_f32, 0_f32);
        for material in materials {
            // A material that no record names neither feeds nor burns.
            let heat = self.items.burns.0.get(material).map(|b| b.at(level));
            let heat = heat.unwrap_or_default();
            if heat.immune {
                return Scorch {
                    fuel: 0.,
                    burn: 0.,
                    stack,
                    smothers: None,
                };
            }
            if contained || heat.volume_ml == 0 {
                fuel += heat.fuel;
                burn += heat.burn;
            } else {
                let rate = (heat.volume_ml as f64 / 1000.) / litres;
                fuel = (f64::from(fuel) + f64::from(heat.fuel) * rate) as f32;
                burn = (f64::from(burn) + f64::from(heat.burn) * rate) as f32;
            }
        }
        let smothers =
            (liquid && fuel < 200.).then_some([(400. * litres) as u32, (1200. * litres) as u32]);
        if smothers.is_none() {
            if count > 1 {
                fuel /= count as f32;
                burn /= count as f32;
            } else if count == 0 {
                burn = 1.;
            }
            fuel *= stack;
        }
        Scorch {
            fuel,
            burn: burn * stack,
            stack,
            smothers,
        }
    }

    /// The charges that a stack loses for `burn`, before the roll.
    pub(crate) fn burnt_charges(&self, def: &ItemDefinition, burn: f32) -> f64 {
        let amount = burn * LEGACY_VOLUME_ML as f32 * def.stack_size as f32;
        f64::from(amount) / (3. * f64::from(def.volume_ml.max(1) as u32))
    }

    /// The damage at which fire destroys an item that does not count by charges.
    pub(crate) fn burn_limit(&self, def: &ItemDefinition) -> u64 {
        3 * (base_volume(def) / LEGACY_VOLUME_ML)
    }

    /// `create_burnproducts` for `lost_mg` of an item. The count is one of
    /// charges for a type that counts by charges, else one of items.
    pub(crate) fn burn_products(&self, def: &ItemDefinition, lost_mg: u64) -> Vec<(Item, u64)> {
        let mut out = Vec::new();
        let count = def.materials.len() as u64;
        if count == 0 {
            return out;
        }
        let share = lost_mg / count;
        for material in &def.materials {
            let Some(burn) = self.items.burns.0.get(material) else {
                continue;
            };
            for (id, efficiency) in &burn.products {
                if *id == def.id {
                    continue;
                }
                let Some(kind) = self.item_kind(id) else {
                    continue;
                };
                let weight = self
                    .definition_for_item(kind)
                    .map_or(0, |d| d.weight_mg.max(0) as u64);
                if weight == 0 {
                    continue;
                }
                let n = (*efficiency * (share / weight) as f32).floor();
                if n > 0. {
                    out.push((kind, n as u64));
                }
            }
        }
        out
    }

    /// `item::flammable`. A fire lights its neighbors with the threshold zero.
    pub(crate) fn flammable(&self, def: &ItemDefinition, threshold: i32) -> bool {
        let count = def.materials.len() as u64;
        if count == 0 {
            return false;
        }
        let (mut flammability, mut per_turn) = (0_i32, 0_u64);
        for material in &def.materials {
            let heat = self.items.burns.0.get(material).map(|b| b.at(1));
            let heat = heat.unwrap_or_default();
            if heat.immune {
                return false;
            }
            flammability = (flammability as f32 + heat.fuel) as i32;
            per_turn += heat.volume_ml;
        }
        if threshold == 0 || flammability <= 0 {
            return flammability > 0;
        }
        per_turn /= count;
        let volume = base_volume(def);
        let flammability = i64::from(flammability);
        let value = if per_turn > 0 && per_turn < volume {
            flammability * per_turn as i64 / volume as i64
        } else {
            flammability * (volume / LEGACY_VOLUME_ML) as i64
        };
        value > i64::from(threshold)
    }

    /// `item::flammable(0)` of a thing made of these materials, such as a
    /// corpse, which has the materials of its monster.
    pub(crate) fn materials_burn<'a>(&self, materials: impl Iterator<Item = &'a String>) -> bool {
        let mut fuel = 0_i32;
        for material in materials {
            let heat = self.items.burns.0.get(material).map(|b| b.at(1));
            let heat = heat.unwrap_or_default();
            if heat.immune {
                return false;
            }
            fuel = (fuel as f32 + heat.fuel) as i32;
        }
        fuel > 0
    }

    /// Extend the field rules by everything that a burning fire reads.
    pub(crate) fn burn_hash(&self, legacy: u64) -> Result<u64> {
        /// Weight, counting by charges and pack size of a product.
        type Unit = (i64, bool, u16);
        #[derive(Serialize)]
        struct Row<'a> {
            material: &'a str,
            heats: Vec<(bool, u64, u32, u32)>,
            products: Vec<(&'a str, u32, Option<Unit>)>,
        }
        let mut hash = Fingerprint::new();
        hash.record(&("burn", legacy))?;
        for (material, burn) in &self.items.burns.0 {
            let heats = burn.heats.iter();
            let products = burn.products.iter().map(|(id, efficiency)| {
                let def = self.item_definition(id);
                let def = def.map(|d| (d.weight_mg, d.count_by_charges, d.default_charges));
                (id.as_str(), efficiency.to_bits(), def)
            });
            hash.record(&Row {
                material,
                heats: heats
                    .map(|h| (h.immune, h.volume_ml, h.fuel.to_bits(), h.burn.to_bits()))
                    .collect(),
                products: products.collect(),
            })?;
        }
        for table in [&self.terrain, &self.furniture] {
            for (name, entry) in &table.entries {
                if let Some(flammable) = entry.site.flammable {
                    hash.record(&(name, flammable))?;
                }
            }
        }
        // Of the other kinds, a fire reads how strong water must be to put
        // it out, and which puddles catch.
        for (kind, rules) in &self.climate.fields {
            if *kind == FieldKind::Fire {
                hash.record(&(kind, rules.half_life, rules.levels(), &rules.nature))
                    .context("field rules")?;
            } else if matches!(kind, FieldKind::Water | FieldKind::SoapyWater) {
                hash.record(&(kind, rules.levels(), &rules.nature))?;
            } else if rules.nature.flammable {
                hash.record(&kind)?;
            }
        }
        Ok(hash.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::Path, sync::OnceLock};

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    fn def(id: &str) -> &'static ItemDefinition {
        data().item_definition(id).unwrap()
    }

    fn close(a: f32, b: f64) {
        assert!((f64::from(a) - b).abs() < 1e-5 * b.abs().max(1.), "{a} {b}");
    }

    /// The fuel and the damage of single items are the numbers that
    /// `item::simulate_burn` gives for their volume and materials. The test
    /// asks for them directly, without a fire.
    #[test]
    fn one_second_of_fire_follows_simulate_burn() {
        let scorch = |id, level, contained| data().scorch(def(id), level, contained);
        for (level, contained, fuel, burn) in [
            (1, false, 200. / 4400., 2. / 4400.),
            (2, false, 0.375, 0.00375),
            (1, true, 3., 0.03),
        ] {
            let got = scorch("2x4", level, contained);
            close(got.fuel, fuel);
            close(got.burn, burn);
        }
        let petrol = scorch("gasoline", 1, false);
        assert_eq!(petrol.smothers, None);
        close(petrol.fuel, 60_000.);
        let loss = data().burnt_charges(def("gasoline"), petrol.burn);
        assert!((loss - 16_666.67).abs() < 0.1, "{loss}");
        let powder = scorch("gunpowder", 1, false);
        close(powder.burn, 4540.);
        let loss = data().burnt_charges(def("gunpowder"), powder.burn);
        assert!((loss - 687_053.3).abs() < 1., "{loss}");
        let water = scorch("water", 1, false);
        assert_eq!(water.smothers, Some([100, 300]));
        assert_eq!(water.burn, 0.);
    }

    /// Glass only melts in a strong fire, an immune material gives nothing,
    /// and the products use the mass that was lost.
    #[test]
    fn products_and_flammability_follow_the_materials() {
        let data = data();
        let bottle = def("bottle_glass");
        assert_eq!(data.scorch(bottle, 1, false).burn, 0.);
        assert!(data.scorch(bottle, 3, false).burn > 0.);
        let shard = data.item_kind("glass_shard").unwrap();
        assert_eq!(data.burn_products(bottle, 200_000), [(shard, 2)]);
        let axe = def("ax");
        let made = data.burn_products(axe, axe.weight_mg as u64);
        let count = |id| {
            let kind = data.item_kind(id).unwrap();
            made.iter().find(|(k, _)| *k == kind).map(|(_, n)| *n)
        };
        assert_eq!(count("scrap"), Some(22));
        assert_eq!(count("ash"), Some(20));
        assert!(data.flammable(def("paper"), 0));
        assert!(!data.flammable(def("rock"), 0));
        assert!(!data.flammable(def("water"), 0));
    }

    /// A fire burns water that is flammable as fuel, so the checksum of the
    /// rules has to see it. The test changes only that in a catalog.
    #[test]
    fn the_checksum_sees_flammable_water() {
        let before = data().burn_hash(0).unwrap();
        for kind in [FieldKind::Water, FieldKind::SoapyWater] {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            let mut changed = Catalog::load(&root).unwrap();
            let rules = changed.climate.fields.get_mut(&kind).unwrap();
            rules.nature.flammable = true;
            assert_ne!(changed.burn_hash(0).unwrap(), before, "{kind:?}");
        }
    }
}
