//! What a TOOLMOD is, which tool takes it and what it changes there, as
//! `islot_mod`, the filter of `iuse::toolmod_attach`, `magazine_compatible`
//! and `ammo_capacity` of BN.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use super::{definitions::Definitions, ItemDefinition, Row};

const BATTERY: &str = "battery";
static NONE: BTreeSet<String> = BTreeSet::new();

/// What a TOOLMOD changes on the tool that it is fitted to.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ToolMod {
    pub acceptable_ammo: BTreeSet<String>,
    pub ammo_modifier: BTreeSet<String>,
    pub capacity_multiplier: f32,
    /// Magazines by ammunition type, `reloads_like` included.
    pub adaptor: BTreeMap<String, BTreeSet<String>>,
}

impl Eq for ToolMod {}

impl Default for ToolMod {
    fn default() -> Self {
        Self {
            acceptable_ammo: BTreeSet::new(),
            ammo_modifier: BTreeSet::new(),
            capacity_multiplier: 1.0,
            adaptor: BTreeMap::new(),
        }
    }
}

impl ToolMod {
    /// Whether CRT has a rule for what the player gains. The power of a UPS or
    /// of the implants has none yet, and a fitted mod never comes off.
    pub(crate) fn usable(&self) -> bool {
        !self.adaptor.is_empty()
    }
}

/// What a tool with its mods does differently.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FittedTool<'a> {
    /// The detachable magazines that it takes.
    pub cells: &'a BTreeSet<String>,
    /// The built-in charge it can hold, zero without a reservoir.
    pub capacity: u32,
    /// These magazines store a load of fuel (welding gas or mana).
    pub fuel: bool,
}

fn text_set(value: &Value) -> BTreeSet<String> {
    value
        .as_array()
        .map_or_else(|| std::slice::from_ref(value), Vec::as_slice)
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// Read the fields of one row into the definition it builds on. A value of an
/// unknown shape is passed over, because earlier releases read none of them.
pub(super) fn apply(record: &impl Row, kind: &str, def: &mut ItemDefinition) {
    if let Some(like) = record.member("reloads_like").and_then(Value::as_str) {
        def.reloads_like = Some(like.to_owned());
    }
    if kind != "TOOLMOD" {
        return;
    }
    let slot = def.tool_mod.get_or_insert_with(Box::default);
    if let Some(ammo) = record.member("acceptable_ammo") {
        slot.acceptable_ammo = text_set(ammo);
    }
    if let Some(ammo) = record.member("ammo_modifier") {
        slot.ammo_modifier.extend(text_set(ammo));
    }
    let number = |value: Option<&Value>| value.and_then(Value::as_f64).map(|n| n as f32);
    if let Some(n) = number(record.member("capacity_multiplier")) {
        slot.capacity_multiplier = n;
    } else if let Some(n) = number(record.edit("proportional", "capacity_multiplier")) {
        slot.capacity_multiplier *= n;
    } else if let Some(n) = number(record.edit("relative", "capacity_multiplier")) {
        slot.capacity_multiplier += n;
    }
    let pairs = record.member("magazine_adaptor").and_then(Value::as_array);
    if let Some(pairs) = pairs.filter(|pairs| !pairs.is_empty()) {
        slot.adaptor.clear();
        for pair in pairs {
            if let Some(ammo) = pair[0].as_str() {
                let mags = text_set(&pair[1]);
                slot.adaptor
                    .entry(ammo.to_owned())
                    .or_default()
                    .extend(mags);
            }
        }
    }
}

/// Add the magazines that are like a named one to the own magazines of each
/// tool and to each adaptor. BN expands one level only.
pub(super) fn finish(definitions: &mut Definitions) {
    let mut like: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for def in definitions.values() {
        if let Some(parent) = &def.reloads_like {
            like.entry(parent.clone())
                .or_default()
                .insert(def.id.clone());
        }
    }
    let expand = |cells: &BTreeSet<String>| {
        let mut all = cells.clone();
        all.extend(
            cells
                .iter()
                .filter_map(|id| like.get(id))
                .flatten()
                .cloned(),
        );
        all
    };
    for def in definitions.values_mut() {
        def.own_cells = expand(&def.tool_cells);
        if let Some(slot) = &mut def.tool_mod {
            for cells in slot.adaptor.values_mut() {
                *cells = expand(cells);
            }
        }
    }
}

impl ItemDefinition {
    /// Whether a flag of a mod counts for the tool that holds it. These four
    /// have `"inherit": false` in BN.
    pub(crate) fn mod_flag_inherits(flag: &str) -> bool {
        !matches!(
            flag,
            "DIAMOND" | "ETHEREAL_ITEM" | "IRREMOVABLE" | "NO_REPAIR"
        )
    }

    /// The filter of `iuse::toolmod_attach` that looks at the two types only:
    /// no UPS mod on a UPS or a tool powered by one, no adaptor on a tool that
    /// cannot be reloaded, and a matching ammunition type.
    pub(crate) fn takes_tool_mod(&self, part: &ItemDefinition) -> bool {
        let Some(slot) = &part.tool_mod else {
            return false;
        };
        let ups = part.flags.contains("USE_UPS")
            && (self.flags.contains("IS_UPS") || self.flags.contains("USE_UPS"));
        if ups || !matches!(self.kind.as_str(), "TOOL" | "TOOL_ARMOR") {
            return false;
        }
        let reloads = slot.adaptor.is_empty() || !self.flags.contains("NO_RELOAD");
        reloads && !slot.acceptable_ammo.is_disjoint(&self.tool_ammo)
    }

    /// The magazines and the reservoir of this tool type with `parts` fitted.
    /// `ups` tells whether a UPS can power it, so a mod may forbid magazines.
    pub(crate) fn fitted_tool<'a>(
        &'a self,
        parts: &[&'a ItemDefinition],
        ups: bool,
    ) -> FittedTool<'a> {
        let slots = || parts.iter().filter_map(|part| part.tool_mod.as_deref());
        let ammo = slots()
            .map(|slot| &slot.ammo_modifier)
            .find(|ammo| !ammo.is_empty())
            .unwrap_or(&self.tool_ammo);
        let adaptor = slots().find(|slot| !slot.adaptor.is_empty());
        let mut capacity = self.tool_capacity;
        for slot in slots() {
            let scaled = f64::from(capacity) * f64::from(slot.capacity_multiplier);
            capacity = scaled as u32;
        }
        let mut cells = &self.own_cells;
        if let Some(slot) = adaptor {
            let found = ammo.iter().find_map(|a| slot.adaptor.get(a));
            cells = found.unwrap_or(&NONE);
            if found.is_some() {
                capacity = 0;
            }
        }
        if ups && parts.iter().any(|part| part.flags.contains("NO_RELOAD")) {
            cells = &NONE;
        }
        // Only the battery reservoir is kept as a charge of the tool.
        if !ammo.contains(BATTERY) && adaptor.is_some() {
            cells = &NONE;
        }
        FittedTool {
            cells,
            capacity,
            fuel: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Catalog;

    fn def<'a>(data: &'a Catalog, id: &str) -> &'a ItemDefinition {
        data.item_definition(id).unwrap()
    }

    /// Count the battery tools of data/json that each mod fits. Read every
    /// definition with the filter of BN, so a change of the data or of the
    /// filter shows here.
    #[test]
    fn each_mod_fits_the_tools_that_bn_offers() {
        let data = crate::catalog::checkout::data();
        for (id, expected) in [
            ("battery_ups", 191),
            ("battery_ups_toggle", 205),
            ("magazine_battery_mod", 170),
            ("magazine_battery_light_mod", 170),
            ("magazine_battery_medium_mod", 170),
            ("magazine_battery_heavy_mod", 170),
            ("double_plutonium_core", 8),
        ] {
            let part = def(data, id);
            let fits = data.item_definitions().filter(|d| d.takes_tool_mod(part));
            assert_eq!(fits.count(), expected, "{id}");
        }
    }

    /// Only the adaptors give the player something that CRT has a rule for.
    /// A UPS mod would take the battery slot away for good.
    #[test]
    fn only_adaptors_can_be_fitted() {
        let data = crate::catalog::checkout::data();
        let usable: Vec<_> = data
            .item_definitions()
            .filter(|d| d.tool_mod.as_ref().is_some_and(|m| m.usable()))
            .map(|d| d.id.as_str())
            .collect();
        let mut usable = usable;
        usable.sort_unstable();
        assert_eq!(
            usable,
            [
                "magazine_battery_heavy_mod",
                "magazine_battery_light_mod",
                "magazine_battery_medium_mod",
                "magazine_battery_mod",
            ]
        );
    }

    /// The adaptor replaces the magazines and the built-in charge, and
    /// `reloads_like` adds the cells that are like the named ones. Compare the
    /// exact sets of BN for a flashlight and elec_shears.
    #[test]
    fn an_adaptor_replaces_cells_and_reservoir() {
        let data = crate::catalog::checkout::data();
        let medium = def(data, "magazine_battery_medium_mod");
        let light = def(data, "flashlight");
        assert_eq!(light.fitted_tool(&[], false).cells.len(), 7);
        let cells = light.fitted_tool(&[medium], false).cells;
        let names: Vec<_> = cells.iter().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "medium_atomic_battery_cell",
                "medium_battery_cell",
                "medium_disposable_cell",
                "medium_plus_battery_cell",
            ]
        );
        let big = def(data, "magazine_battery_mod");
        assert_eq!(light.fitted_tool(&[big], false).cells.len(), 7);
        let shears = def(data, "elec_shears");
        assert_eq!(shears.fitted_tool(&[], false).capacity, 100);
        assert_eq!(shears.fitted_tool(&[medium], false).capacity, 0);
        // The first adaptor decides.
        let heavy = def(data, "magazine_battery_heavy_mod");
        let both = light.fitted_tool(&[medium, heavy], false).cells;
        assert!(both.contains("medium_battery_cell") && !both.contains("heavy_battery_cell"));
        // A UPS mod takes the magazines only when a UPS can power the tool.
        let ups = def(data, "battery_ups");
        assert_eq!(light.fitted_tool(&[ups], false).cells.len(), 7);
        assert!(light.fitted_tool(&[ups], true).cells.is_empty());
    }

    /// Each mod multiplies the capacity and drops the fraction at once, as BN
    /// does in `ammo_capacity`.
    #[test]
    fn each_multiplier_truncates_on_its_own() {
        let tool = ItemDefinition {
            kind: "TOOL".into(),
            tool_capacity: 5,
            ..Default::default()
        };
        let part = ItemDefinition {
            tool_mod: Some(Box::new(ToolMod {
                capacity_multiplier: 1.5,
                ..Default::default()
            })),
            ..Default::default()
        };
        assert_eq!(tool.fitted_tool(&[&part], false).capacity, 7);
        assert_eq!(tool.fitted_tool(&[&part, &part], false).capacity, 10);
    }
}
