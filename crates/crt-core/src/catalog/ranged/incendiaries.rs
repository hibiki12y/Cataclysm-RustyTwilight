//! Tools that burn down or burst without an `explosion` object: Molotov
//! cocktails, acid bombs, incendiary grenades and firecrackers.
use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Serialize;
use serde_json::Value;

use super::{Catalog, ExplosionStats, Item, ItemDefinition};
use crate::fingerprint::Fingerprint;
use anyhow::Result;

/// What a tool without an `explosion` record does when it goes off.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum ThrownTool {
    Molotov,
    Acid,
    Incendiary,
    Firecracker,
    FirecrackerPack,
}

impl ThrownTool {
    /// Bangs in a fresh pack of firecrackers (`src/iuse.cpp:3656`).
    pub(crate) const BANGS: u8 = 26;
    /// Fuse charges that `iuse::firecracker` sets in C++ (`src/iuse.cpp:3711`).
    const FIRECRACKER_CHARGES: u16 = 2;

    fn from_action(action: &str) -> Option<Self> {
        match action {
            "MOLOTOV_LIT" => Some(Self::Molotov),
            "ACIDBOMB_ACT" => Some(Self::Acid),
            "GRENADE_INC_ACT" => Some(Self::Incendiary),
            "FIRECRACKER_ACT" => Some(Self::Firecracker),
            "FIRECRACKER_PACK_ACT" => Some(Self::FirecrackerPack),
            _ => None,
        }
    }

    pub(crate) fn reach(self) -> u16 {
        match self {
            Self::Molotov | Self::Acid => 1,
            Self::Incendiary => 5,
            Self::Firecracker | Self::FirecrackerPack => 0,
        }
    }

    pub(crate) fn hiss(self) -> Option<u8> {
        match self {
            Self::Incendiary | Self::Firecracker => Some(40),
            Self::FirecrackerPack => Some(30),
            Self::Molotov | Self::Acid => None,
        }
    }

    pub(crate) fn burns_down(self) -> bool {
        matches!(
            self,
            Self::Incendiary | Self::Firecracker | Self::FirecrackerPack
        )
    }
}

#[derive(Debug, Default)]
pub(super) struct ThrownTools {
    kinds: BTreeMap<Item, ThrownTool>,
    /// Unlit incendiary grenade -> (its active type, seconds after a throw).
    pins: BTreeMap<Item, (Item, u16)>,
    rules: OnceLock<u64>,
}

fn action_names(action: &Value) -> impl Iterator<Item = &str> {
    let single = action.as_str().into_iter();
    let list = action
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str);
    single.chain(list)
}

impl ThrownTools {
    pub(super) fn add(&mut self, item: Item, data: &Value) {
        if let Some(kind) = action_names(&data["use_action"]).find_map(ThrownTool::from_action) {
            self.kinds.insert(item, kind);
        }
    }

    pub(super) fn link(&mut self, item: Item, active: Item, fuse: Option<u16>) {
        if self.kinds.get(&active) == Some(&ThrownTool::Incendiary) {
            if let Some(fuse) = fuse.filter(|&n| n > 0) {
                self.pins.insert(item, (active, fuse));
            }
        }
    }
}

impl Catalog {
    pub fn thrown_tool(&self, item: Item) -> Option<ThrownTool> {
        self.items.ranged.incendiaries.kinds.get(&item).copied()
    }

    /// Stats for the throw journal: damage 0, radius = reach.
    /// Molotov and Acid: fuse 0. An unlit incendiary grenade: `target_charges`.
    pub(crate) fn thrown_preview(&self, item: Item) -> Option<ExplosionStats> {
        let table = &self.items.ranged.incendiaries;
        if let Some(&(_, fuse)) = table.pins.get(&item) {
            return Some(ExplosionStats {
                fuse,
                ..ExplosionStats::pressure(0, ThrownTool::Incendiary.reach())
            });
        }
        let kind = *table.kinds.get(&item)?;
        match kind {
            ThrownTool::Molotov | ThrownTool::Acid => {
                Some(ExplosionStats::pressure(0, kind.reach()))
            }
            ThrownTool::Incendiary | ThrownTool::Firecracker | ThrownTool::FirecrackerPack => None,
        }
    }

    /// Preview with fuse 0 for the three types that burn down.
    pub(crate) fn lit_preview(&self, item: Item) -> Option<ExplosionStats> {
        let kind = self.thrown_tool(item).filter(|k| k.burns_down())?;
        Some(ExplosionStats::pressure(0, kind.reach()))
    }

    /// Active type and pin target of an unlit incendiary grenade, if any.
    pub(crate) fn incendiary_pin(&self, item: Item) -> Option<(Item, u16)> {
        self.items.ranged.incendiaries.pins.get(&item).copied()
    }

    /// Seconds from lighting to the first event: `C * T + 1`, the pack always 3.
    /// Returns `None` when `turns_per_charge` is 0 (the type never finishes).
    pub(crate) fn fresh_fuse(&self, item: Item) -> Option<u16> {
        let kind = self.thrown_tool(item).filter(|k| k.burns_down())?;
        let def: &ItemDefinition = self.definition_for_item(item)?;
        if def.turns_per_charge == 0 {
            return None;
        }
        let turns = match kind {
            ThrownTool::Incendiary => def
                .tool_capacity
                .checked_mul(def.turns_per_charge)?
                .checked_add(1)?,
            ThrownTool::Firecracker => u32::from(ThrownTool::FIRECRACKER_CHARGES)
                .checked_mul(def.turns_per_charge)?
                .checked_add(1)?,
            ThrownTool::FirecrackerPack => 3,
            ThrownTool::Molotov | ThrownTool::Acid => return None,
        };
        u16::try_from(turns).ok()
    }

    /// The lit type of `FIRECRACKER` and `FIRECRACKER_PACK`, which C++ names.
    pub(crate) fn lit_by_hand(&self, action: &str) -> Option<Item> {
        let id = match action {
            "FIRECRACKER" => "firecracker_act",
            "FIRECRACKER_PACK" => "firecracker_pack_act",
            _ => return None,
        };
        self.item_kind(id)
    }

    /// Fingerprint of the incendiary table for games with this rule enabled.
    pub(crate) fn thrown_rules(&self) -> Result<u64> {
        let table = &self.items.ranged.incendiaries;
        if let Some(&rules) = table.rules.get() {
            return Ok(rules);
        }
        let mut hash = Fingerprint::new();
        let kinds: BTreeMap<_, _> = table
            .kinds
            .iter()
            .map(|(&item, &kind)| {
                let def = self.definition_for_item(item);
                let revert = def.and_then(|d| d.revert_to.as_deref());
                (
                    self.item_id(item),
                    (
                        kind,
                        self.fresh_fuse(item),
                        self.thrown_preview(item),
                        revert,
                    ),
                )
            })
            .collect();
        let pins: BTreeMap<_, _> = table
            .pins
            .iter()
            .map(|(&item, &(active, fuse))| {
                (
                    self.item_id(item),
                    (self.item_id(active), fuse, self.thrown_preview(item)),
                )
            })
            .collect();
        hash.record(&("BN incendiaries", kinds, pins))?;
        let rules = hash.finish();
        let _ = table.rules.set(rules);
        Ok(rules)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::Path;

    fn data() -> Catalog {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    }

    /// What: check the full catalog classification, fresh fuses and previews.
    /// Why: `ACT_ON_RANGED_HIT` covers 22 unrelated items, so only the five
    /// action ids may enter `thrown_tool`, and `molotov` must stay unpinned.
    /// How: scan every item in the real BN catalog.
    #[test]
    fn catalog_classifies_only_the_five_incendiary_actions() {
        let data = data();
        let found: BTreeSet<_> = data
            .item_definitions()
            .filter_map(|def| {
                let item = data.item_kind(&def.id)?;
                Some((def.id.as_str(), data.thrown_tool(item)?))
            })
            .collect();
        let expected: BTreeSet<_> = [
            ("molotov_lit", ThrownTool::Molotov),
            ("acidbomb", ThrownTool::Acid),
            ("grenade_inc_act", ThrownTool::Incendiary),
            ("firecracker_act", ThrownTool::Firecracker),
            ("firecracker_pack_act", ThrownTool::FirecrackerPack),
        ]
        .into_iter()
        .collect();
        assert_eq!(found, expected);

        let kind = |id| data.item_kind(id).unwrap();
        assert_eq!(data.fresh_fuse(kind("grenade_inc_act")), Some(6));
        assert_eq!(data.fresh_fuse(kind("firecracker_act")), Some(3));
        assert_eq!(data.fresh_fuse(kind("firecracker_pack_act")), Some(3));
        assert_eq!(data.fresh_fuse(kind("molotov_lit")), None);
        assert_eq!(data.fresh_fuse(kind("acidbomb")), None);
        assert_eq!(data.thrown_preview(kind("molotov")), None);
        assert_eq!(
            data.thrown_preview(kind("grenade_inc"))
                .map(|s| (s.fuse, s.radius)),
            Some((5, 5))
        );
        assert_eq!(
            data.thrown_preview(kind("molotov_lit"))
                .map(|s| (s.fuse, s.radius)),
            Some((0, 1))
        );
        assert_eq!(
            data.thrown_preview(kind("acidbomb"))
                .map(|s| (s.fuse, s.radius)),
            Some((0, 1))
        );
        assert_eq!(
            data.lit_by_hand("FIRECRACKER"),
            Some(kind("firecracker_act"))
        );
        assert_eq!(
            data.lit_by_hand("FIRECRACKER_PACK"),
            Some(kind("firecracker_pack_act"))
        );
    }
}
