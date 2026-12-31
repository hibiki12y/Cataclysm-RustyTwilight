//! What BN's `salvage.cpp` gets out of an item: the table of materials and
//! the arithmetic of yields, time and losses. Nothing here knows the world.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;

use crate::{
    catalog::optional::{Layers, Selection},
    random::Random,
};

pub(crate) const RECORDS: Selection = Selection {
    kinds: &["material", "tool_quality"],
    project: |record| {
        record
            .pick(|key| {
                matches!(
                    key,
                    "type"
                        | "id"
                        | "abstract"
                        | "copy-from"
                        | "density"
                        | "salvaged_into"
                        | "salvagable_materials"
                        | "extend"
                        | "delete"
                )
            })
            .map(Some)
    },
    whole: |value| value,
};

/// One material: what cutting gives, how dense it is and which qualities of a
/// tool cut it. Without a quality it cannot be cut at all.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Scrap {
    pub product: Option<String>,
    pub density: i64,
    pub qualities: BTreeSet<String>,
}

/// The salvage rules of one data set.
#[derive(Debug, Default)]
pub(crate) struct SalvageCatalog {
    materials: BTreeMap<String, Scrap>,
}

#[derive(Clone, Debug, Default)]
struct Entry {
    product: Option<String>,
    density: i64,
    listed: BTreeSet<String>,
}

struct Pending {
    quality: bool,
    id: String,
    parent: String,
    row: Value,
}

impl SalvageCatalog {
    pub(crate) fn load_layers(data: Layers) -> Result<Self> {
        Self::build(&data.rows_and_base_len(&RECORDS)?.0)
    }

    /// BN's loader: a copy takes the values that its parent has then, and each
    /// list of a quality adds to one global set that nothing empties.
    fn build(rows: &[Value]) -> Result<Self> {
        let mut materials = BTreeMap::<String, Entry>::new();
        let mut qualities = BTreeMap::<String, Entry>::new();
        let mut cuts = BTreeMap::<String, BTreeSet<String>>::new();
        let mut pending = Vec::new();
        for row in rows {
            let quality = match row["type"].as_str() {
                Some("material") => false,
                Some("tool_quality") => true,
                _ => bail!("unexpected salvage record"),
            };
            let id = row["id"]
                .as_str()
                .or_else(|| row["abstract"].as_str())
                .context("salvage record without id")?
                .to_owned();
            match row["copy-from"].as_str() {
                Some(parent) => pending.push(Pending {
                    quality,
                    id,
                    parent: parent.to_owned(),
                    row: row.clone(),
                }),
                None => {
                    let table = if quality {
                        &mut qualities
                    } else {
                        &mut materials
                    };
                    let entry = apply(Entry::default(), row, &id)?;
                    if quality {
                        add_cuts(&mut cuts, &id, &entry);
                    }
                    table.insert(id, entry);
                }
            }
            // A copy resolves as soon as its parent is there.
            let mut left = Vec::new();
            for source in pending.drain(..) {
                let table = if source.quality {
                    &mut qualities
                } else {
                    &mut materials
                };
                if let Some(parent) = table.get(&source.parent).cloned() {
                    let entry = apply(parent, &source.row, &source.id)?;
                    if source.quality {
                        add_cuts(&mut cuts, &source.id, &entry);
                    }
                    table.insert(source.id, entry);
                } else {
                    left.push(source);
                }
            }
            pending = left;
        }
        while !pending.is_empty() {
            let count = pending.len();
            let mut left = Vec::new();
            for source in pending {
                let table = if source.quality {
                    &mut qualities
                } else {
                    &mut materials
                };
                if let Some(parent) = table.get(&source.parent).cloned() {
                    let entry = apply(parent, &source.row, &source.id)?;
                    if source.quality {
                        add_cuts(&mut cuts, &source.id, &entry);
                    }
                    table.insert(source.id, entry);
                } else {
                    left.push(source);
                }
            }
            ensure!(
                left.len() < count,
                "salvage record {} has a missing parent or a copy-from cycle",
                left[0].id
            );
            pending = left;
        }
        let materials = materials
            .into_iter()
            .map(|(id, entry)| {
                let qualities = cuts.remove(&id).unwrap_or_default();
                let scrap = Scrap {
                    product: entry.product,
                    density: entry.density,
                    qualities,
                };
                (id, scrap)
            })
            .collect();
        Ok(Self { materials })
    }

    /// A material that some tool can cut.
    pub fn cuttable(&self, material: &str) -> Option<&Scrap> {
        self.materials
            .get(material)
            .filter(|scrap| !scrap.qualities.is_empty())
    }

    /// The product of any material, also of one that no tool cuts.
    pub fn product(&self, material: &str) -> Option<&str> {
        self.materials.get(material)?.product.as_deref()
    }

    /// BN's `minimal_weight_to_cut`: the lightest product of all materials.
    pub fn least_weight<'a>(
        &self,
        materials: impl Iterator<Item = &'a str>,
        unit: impl Fn(&str) -> Option<u64>,
    ) -> Option<u64> {
        materials
            .filter_map(|m| self.product(m).and_then(&unit))
            .min()
    }

    /// BN's `salvage_results`: the exact amounts before any loss, in the order
    /// of the product ids. Every material counts in the share, also those that
    /// give nothing. BN does not ask here which tools there are.
    pub fn yields<'a>(
        &self,
        materials: impl ExactSizeIterator<Item = &'a str>,
        weight_mg: u64,
        unit: impl Fn(&str) -> Option<u64>,
    ) -> BTreeMap<String, f32> {
        let share = 1.0_f32 / materials.len() as f32;
        let mut all = BTreeMap::new();
        for material in materials {
            let Some(product) = self.cuttable(material).and_then(|s| s.product.as_ref()) else {
                continue;
            };
            let Some(one) = unit(product).filter(|&n| n > 0) else {
                continue;
            };
            *all.entry(product.clone()).or_insert(0.0) += weight_mg as f32 * share / one as f32;
        }
        all
    }

    /// The materials that BN's `prompt_warnings` names. `can_cut` says if a
    /// tool for the material is there. BN is silent on a share that is too
    /// light for one piece of the product.
    pub fn without_tool<'a>(
        &self,
        materials: impl ExactSizeIterator<Item = &'a str>,
        weight_mg: u64,
        unit: impl Fn(&str) -> Option<u64>,
        can_cut: impl Fn(&Scrap) -> bool,
    ) -> Vec<&'a str> {
        let share = weight_mg / (materials.len() as u64).max(1);
        materials
            .filter(|material| {
                self.materials.get(*material).is_some_and(|scrap| {
                    let one = scrap.product.as_deref().and_then(&unit);
                    one.is_some_and(|one| one <= share) && !can_cut(scrap)
                })
            })
            .collect()
    }

    /// BN's `moves_to_salvage`, which truncates after each material.
    pub fn moves<'a>(
        &self,
        materials: impl ExactSizeIterator<Item = &'a str>,
        weight_mg: u64,
    ) -> u32 {
        let share = 1.0_f32 / materials.len() as f32;
        let mut time = 0_i64;
        for material in materials {
            if let Some(scrap) = self.cuttable(material) {
                let add = scrap.density as f32 * share * weight_mg as f32 / 10000.0;
                time = (time as f32 + add) as i64;
            }
        }
        u32::try_from(time.max(0)).unwrap_or(u32::MAX)
    }
}

fn add_cuts(cuts: &mut BTreeMap<String, BTreeSet<String>>, quality: &str, entry: &Entry) {
    for material in &entry.listed {
        cuts.entry(material.clone())
            .or_default()
            .insert(quality.to_owned());
    }
}

fn names(value: &Value) -> BTreeSet<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The record on top of what it copies.
fn apply(mut entry: Entry, row: &Value, id: &str) -> Result<Entry> {
    if let Some(density) = row.get("density") {
        entry.density = density
            .as_i64()
            .with_context(|| format!("invalid density of {id}"))?;
    }
    if let Some(product) = row.get("salvaged_into") {
        let product = product
            .as_str()
            .with_context(|| format!("invalid salvaged_into of {id}"))?;
        entry.product = Some(product.to_owned()).filter(|p| p != "null");
    }
    if let Some(list) = row.get("salvagable_materials") {
        entry.listed = names(list);
    }
    entry
        .listed
        .extend(names(&row["extend"]["salvagable_materials"]));
    for gone in names(&row["delete"]["salvagable_materials"]) {
        entry.listed.remove(&gone);
    }
    Ok(entry)
}

/// The draws of BN's `complete_salvage`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Loss {
    /// Experience in fabrication, at most level 1.
    pub practice: u32,
    /// What is left of each yield.
    pub factor: f32,
}

/// BN draws in this order: the practice, the chance of entropy from skill and
/// three dice against dexterity. Damage costs a part and draws nothing.
pub(crate) fn loss(skill: u8, dexterity: u8, damage_level: u8, rolls: &mut Random) -> Loss {
    let mut factor = 1.0_f32;
    let practice = rolls.below(6) as u32;
    if rolls.below(10) < u64::from(10_u8.saturating_sub(skill).max(5)) {
        factor *= 0.95;
    }
    let dice: u64 = (0..3).map(|_| 1 + rolls.below(4)).sum();
    if dice > u64::from(dexterity) {
        factor *= 0.95;
    }
    if damage_level > 0 {
        factor *= 0.8_f64.powi(i32::from(damage_level)).min(1.0) as f32;
    }
    Loss { practice, factor }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The weight of one unit of each product, from the real catalog.
    fn real(id: &str) -> Option<u64> {
        let data = crate::catalog::checkout::data();
        data.item_definition(id).map(|d| d.weight_mg as u64)
    }

    fn table() -> &'static SalvageCatalog {
        crate::catalog::checkout::data().salvage_catalog().unwrap()
    }

    /// Why: acceptance line 2, only materials with a product and a quality
    /// give anything. How: count them in the real data and name the four that
    /// have a product but no quality.
    #[test]
    fn only_34_materials_can_be_cut() {
        let t = table();
        assert_eq!(
            t.materials.values().filter(|s| s.product.is_some()).count(),
            38
        );
        let cuttable = t
            .materials
            .keys()
            .filter(|m| t.cuttable(m).is_some_and(|s| s.product.is_some()))
            .count();
        assert_eq!(cuttable, 34);
        for id in ["cardboard", "dry_plant", "paper", "scute"] {
            assert!(t.product(id).is_some() && t.cuttable(id).is_none(), "{id}");
        }
    }

    /// Why: acceptance line 1, yields and time follow BN's `f32` sums. How:
    /// numbers worked out from `salvage_results` and `moves_to_salvage` for
    /// items of the base game, by their weight and materials.
    #[test]
    fn yields_and_moves_follow_bn() {
        let t = table();
        let data = crate::catalog::checkout::data();
        let of = |id: &str| {
            let def = data.item_definition(id).unwrap();
            let weight = def.weight_for(def.default_charges.max(1));
            let materials = || def.materials.iter().map(String::as_str).collect::<Vec<_>>();
            let yields = t.yields(materials().into_iter(), weight, real);
            (t.moves(materials().into_iter(), weight), yields, weight)
        };
        let floor = |yields: &BTreeMap<String, f32>, factor: f32| {
            yields
                .iter()
                .map(|(id, n)| (id.clone(), (factor * n).floor() as u32))
                .collect::<Vec<_>>()
        };
        let pair = |a: &str, n| (a.to_owned(), n);
        let (moves, yields, weight) = of("jeans");
        assert_eq!((moves, weight), (180, 600_000));
        assert_eq!(floor(&yields, 1.0), [pair("rag", 7)]);
        assert_eq!(floor(&yields, 0.95 * 0.95), [pair("rag", 6)]);
        let (moves, yields, _) = of("sword_metal");
        assert_eq!(moves, 4500);
        assert_eq!(floor(&yields, 0.95), [pair("scrap", 28)]);
        // Ceramic counts in the share and gives nothing.
        let (moves, yields, _) = of("minireactor");
        assert_eq!(moves, 35_379);
        assert_eq!(floor(&yields, 1.0), [pair("alloy_sheet", 22)]);
        // Equal products of two materials are added before the rounding.
        let (moves, yields, _) = of("armor_scrapsuit");
        assert_eq!(moves, 39_089);
        assert_eq!(floor(&yields, 1.0), [pair("scrap", 190)]);
        let (moves, yields, _) = of("helmet_army");
        assert_eq!(moves, 1244);
        assert_eq!(
            floor(&yields, 0.95),
            [pair("kevlar_plate", 2), pair("plastic_chunk", 13)]
        );
    }

    /// What: a cut gives the shares of both materials, and BN names those
    /// without a tool. Why: BN's `complete_salvage` never asks for the tools.
    /// How: two materials give the same scrap but need different tools.
    #[test]
    fn a_missing_tool_is_named_but_costs_no_share() {
        let table = SalvageCatalog::build(&[
            json!({"type":"material","id":"a","salvaged_into":"scrap"}),
            json!({"type":"material","id":"b","salvaged_into":"scrap"}),
            json!({"type":"tool_quality","id":"A","salvagable_materials":["a"]}),
            json!({"type":"tool_quality","id":"B","salvagable_materials":["b"]}),
        ])
        .unwrap();
        let unit = |_: &str| Some(50);
        let named = |weight| {
            table.without_tool(["a", "b"].into_iter(), weight, unit, |s| {
                s.qualities.contains("A")
            })
        };
        assert_eq!(
            table.yields(["a", "b"].into_iter(), 250, unit)["scrap"],
            5.0
        );
        assert_eq!(named(250), ["b"]);
        assert_eq!(named(100), ["b"]);
        // BN does not warn of a share that is too small for one piece.
        assert!(named(99).is_empty());
    }

    /// Why: acceptance line 1, skill changes only the chance of one loss of
    /// 5 percent, dexterity of another, and damage cuts a fixed part. How:
    /// many seeds, with the shares of BN's dice.
    #[test]
    fn losses_follow_the_dice_of_bn() {
        let mut shares = [0_u32; 3];
        for seed in 0..20_000 {
            let got = loss(5, 8, 0, &mut Random(seed));
            assert!(got.practice <= 5);
            let slot = if got.factor == 1.0 {
                0
            } else if got.factor == 0.95 {
                1
            } else {
                assert_eq!(got.factor, 0.95_f32 * 0.95);
                2
            };
            shares[slot] += 1;
            assert_eq!(loss(0, 12, 0, &mut Random(seed)).factor, 0.95);
            let worn = [0.8_f32, 0.64, 0.512, 0.4096];
            for (level, part) in (1..).zip(worn) {
                let hurt = loss(0, 12, level, &mut Random(seed)).factor;
                assert!((hurt - 0.95 * part).abs() < 1e-6, "{level}");
            }
        }
        for (got, want) in shares.into_iter().zip([34.4, 50.0, 15.6]) {
            assert!((f64::from(got) / 200.0 - want).abs() < 1.5, "{got}");
        }
        let (mut a, mut b) = (Random(7), Random(7));
        loss(0, 2, 4, &mut a);
        loss(10, 18, 0, &mut b);
        assert_eq!(a, b);
    }

    /// Why: a mod changes the lists with `extend` and `delete`, and copies can
    /// come before their parent. BN never takes a material out of the set.
    /// How: small records, one of each case, and a missing parent.
    #[test]
    fn copies_and_mods_change_the_lists() {
        let rows = [
            json!({"type":"material","id":"child","copy-from":"cloth"}),
            json!({"type":"material","id":"cloth","density":3,"salvaged_into":"rag"}),
            json!({"type":"material","id":"other","density":9,"salvaged_into":"nothing"}),
            json!({"type":"tool_quality","id":"SAW","salvagable_materials":["cloth"]}),
            json!({"type":"tool_quality","id":"FINE","copy-from":"SAW",
                "extend":{"salvagable_materials":["other"]},
                "delete":{"salvagable_materials":["cloth"]}}),
            json!({"type":"tool_quality","id":"SAW","salvagable_materials":[]}),
        ];
        let t = SalvageCatalog::build(&rows).unwrap();
        assert_eq!(
            t.cuttable("cloth").unwrap().qualities,
            ["SAW".into()].into()
        );
        assert_eq!(
            t.cuttable("other").unwrap().qualities,
            ["FINE".into()].into()
        );
        assert!(t.cuttable("child").is_none());
        assert_eq!(t.product("child"), Some("rag"));
        assert_eq!(
            t.least_weight(["cloth", "other"].into_iter(), |id| {
                (id == "rag").then_some(5)
            }),
            Some(5)
        );
        let lost = [json!({"type":"material","id":"a","copy-from":"b"})];
        assert!(SalvageCatalog::build(&lost).is_err());
    }
}
