//! BN's obsolete gun fault "Dusty" (`fault_gun_clogged`). Only a BN save can
//! hold it. It changes no shot, and "Wipe clean" removes it.
use super::super::{
    super::{gates::ITEMS_GUN_UPKEEP_CLOG, World},
    Item,
};
use crate::{
    character::NativeItemState, crafting::GunMaintenance, fingerprint::Fingerprint, Catalog,
    UseRule,
};
use anyhow::Result;

pub(in crate::world) const DUSTY: &str = "fault_gun_clogged";

/// Whether a game or import with this gate can hold the faults of `state`.
pub(in crate::world) fn faults_allowed(state: &NativeItemState, open: bool) -> bool {
    state.faults.is_empty() || (open && state.faults.iter().all(|id| id == DUSTY))
}

/// Whether an item of this type can have the fault: a gun, a gun mod, or
/// what a use turns into one (a folding gun of Arcana).
pub(in crate::world) fn takes_dust(data: &Catalog, kind: Item) -> bool {
    let firearm = |kind| {
        data.gun_mod_stats(kind).is_some()
            || data
                .definition_for_item(kind)
                .is_some_and(|d| matches!(d.kind.as_str(), "GUN" | "GUNMOD"))
    };
    firearm(kind)
        || data.definition_for_item(kind).is_some_and(|d| {
            d.uses.iter().any(|(_, action)| {
                matches!(&action.rule, UseRule::Transform(rule)
                    if data.item_kind(&rule.target).is_some_and(firearm))
            })
        })
}

/// The same as [`faults_allowed`] for the record of an item of this type.
pub(in crate::world) fn item_faults_allowed(
    data: &Catalog,
    kind: Item,
    state: &NativeItemState,
    open: bool,
) -> bool {
    faults_allowed(state, open) && (state.faults.is_empty() || takes_dust(data, kind))
}

/// The same for a row of an import, which also brings the state of the
/// magazine in a gun. A magazine never has the fault.
pub(in crate::world) fn imported_faults_allowed(state: &NativeItemState, open: bool) -> bool {
    faults_allowed(state, open)
        && state
            .magazine
            .as_ref()
            .map_or(true, |m| faults_allowed(m, false))
}

impl World<'_> {
    /// The item or a part that is fitted to it has BN's fault "Dusty".
    pub fn dusty(&self, id: u64) -> bool {
        let has = |id| {
            self.item_state(id)
                .is_some_and(|state| state.faults.contains(DUSTY))
        };
        has(id) || self.gun_mods(id).any(|(part, _)| has(part))
    }

    /// Whether a saved report of wiping `id` can come from this game.
    pub fn wipe_report_fits(&self, id: u64, completed: bool) -> bool {
        self.in_wave(ITEMS_GUN_UPKEEP_CLOG) && (!completed || !self.dusty(id))
    }

    /// BN's mend_item_finish erases the fault from the gun and each fitted part.
    pub(in crate::world) fn wipe_dust(&mut self, id: u64) -> Result<()> {
        let parts: Vec<_> = self.gun_mods(id).map(|(part, _)| part).collect();
        for id in std::iter::once(id).chain(parts) {
            if self
                .item_state(id)
                .is_some_and(|state| state.faults.contains(DUSTY))
            {
                self.update_item_state(id, |state| {
                    state.faults.remove(DUSTY);
                })?;
            }
        }
        Ok(())
    }

    /// The checksum of the maintenance rules keeps the six methods that
    /// released games have. This binds the whole of the later one.
    pub(in crate::world) fn record_dust_rules(&self, hash: &mut Fingerprint) -> Result<()> {
        if self.gun_maintenance_enabled() && self.in_wave(ITEMS_GUN_UPKEEP_CLOG) {
            let recipes = self.map().catalog().recipe_catalog()?;
            hash.record(&(
                "BN obsolete gun fault",
                recipes.gun_service(GunMaintenance::Wipe),
            ))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        character::StartingItem, crafting::ItemWork::Maintain, MapSpec, Outcome, Point, Wave, World,
    };
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use GunMaintenance::Wipe;

    /// A tiny data set with one gun, a tool that folds out into it and BN's
    /// obsolete fault, whose wipe has these requirements.
    fn invented(requirements: Value) -> &'static Catalog {
        let item = |kind: &str, id: &str, more: Value| {
            let mut row = json!({"type":kind,"id":id,"name":id,"weight":"100 g",
                "volume":"100 ml","material":"steel","symbol":"/"});
            let fields = row.as_object_mut().unwrap();
            fields.extend(more.as_object().unwrap().clone());
            row
        };
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".",
                "flags":"TRANSPARENT"},
            item("GUN", "test_gun", json!({"skill":"pistol"})),
            item("TOOL", "folded", json!({"use_action":{"type":"transform","target":"test_gun"}})),
            item("GENERIC", "brick", json!({})),
            {"type":"fault","id":DUSTY,"name":{"str":"Dusty"},"description":"Dust.",
                "mending_methods":[{"id":"mend_fault_gun_clogged","name":"Wipe clean",
                    "success_msg":"Done.","time":"1 s","skills":[],
                    "requirements":requirements}],"flags":["SILENT"]},
        ]);
        // The recipe tables are read from a directory, not from a string.
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-dust-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("rows.json"), rows.to_string()).unwrap();
        let data = Box::leak(Box::new(Catalog::load(&dir).unwrap()));
        data.recipe_catalog().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        data
    }

    fn bench(data: &'static Catalog, wave: Option<Wave>) -> World<'static> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.prepare_gun_mods().unwrap();
        w.prepare_advanced_gun_mods().unwrap();
        w.prepare_burst_fire().unwrap();
        w.prepare_gun_reliability().unwrap();
        w.enable_repair_outcomes(7).unwrap();
        w.prepare_gun_maintenance().unwrap();
        w
    }

    /// A current campaign binds the whole wipe rule in its item checksum, so
    /// a changed requirement cannot pass unseen. A campaign of an earlier
    /// wave keeps its checksum. Compare the checksum of two data sets that
    /// differ only in one requirement of the wipe.
    #[test]
    fn only_a_current_campaign_binds_the_wipe_rule() {
        let plain = invented(json!({}));
        let other = invented(json!({"qualities":[{"id":"SCREW","level":1}]}));
        for wave in [None, Some(Wave::CURRENT)] {
            let rules = |data| bench(data, wave).item_rules().unwrap();
            assert_eq!(rules(plain) != rules(other), wave.is_some());
        }
    }

    /// The checksum of the released methods leaves the wipe out, so wiping
    /// itself compares the rule of a caller with the rule of the world. Give
    /// a dusty gun a catalog that asks for nothing where the world asks for a
    /// screwdriver: it is refused and costs no time.
    #[test]
    fn wiping_takes_only_the_rule_of_the_world() {
        let strict = invented(json!({"qualities":[{"id":"SCREW","level":1}]}));
        let lax = invented(json!({}));
        let mut w = bench(strict, Some(Wave::CURRENT));
        let id = give(&mut w, "test_gun");
        w.update_item_state(id, |s| {
            s.faults.insert(DUSTY.into());
        })
        .unwrap();
        let lax = lax.recipe_catalog().unwrap();
        let error = w.item_work(lax, id, Maintain(Wipe)).unwrap_err();
        assert!(error.to_string().contains("rules changed"), "{error}");
        assert_eq!(w.elapsed_moves(), 0);
    }

    /// Only a gun, a gun mod and what a use turns into one can be dusty. A
    /// brick cannot get the fault, and the folded tool of a gun can.
    #[test]
    fn only_firearms_can_be_dusty() {
        let mut w = bench(invented(json!({})), Some(Wave::CURRENT));
        for (name, can) in [("test_gun", true), ("folded", true), ("brick", false)] {
            let id = give(&mut w, name);
            let change = w.update_item_state(id, |s| {
                s.faults.insert(DUSTY.into());
            });
            assert_eq!((change.is_ok(), w.dusty(id)), (can, can), "{name}");
        }
    }

    fn give(w: &mut World<'_>, id: &str) -> u64 {
        let row = StartingItem {
            id: id.into(),
            count: 1,
            ..Default::default()
        };
        let ids = w.place_bn_stack(Point { x: 2, y: 0 }, &[row]).unwrap();
        assert!(matches!(w.pickup(ids[0]), Outcome::PickedUp(_)), "{id}");
        ids[0]
    }
}
