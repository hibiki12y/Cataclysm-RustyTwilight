//! Reinforced melee weapons, and the parts that a fragile weapon breaks into
//! (BN's Character::handle_melee_wear).
use super::super::{history::Part, History};
#[cfg(feature = "lua")]
use crate::Action;
use crate::{
    crafting::{Adjustment, Alterations},
    world::{
        features::subsystem::Subsystem,
        gates,
        items::{standing_vessel, Batch, ItemDrop},
        World,
    },
    DurabilityStats, Item, Outcome, WeaponStats,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// One stored BN item: a whole object or one stack of charges.
struct Piece<'a> {
    kind: &'a str,
    chip: u32,
    volume_ml: u64,
}

/// Indexes into the pieces.
#[derive(Debug, Default, Eq, PartialEq)]
struct Build {
    /// The first piece with the smallest chip resistance, and that value.
    weakest: Option<(usize, u32)>,
    /// The first piece with the largest volume.
    biggest: Option<usize>,
}

/// The components with no say in the wear odds, because they are padding.
const PADDING: [&str; 3] = ["rag", "leather", "fur"];

fn inspect(pieces: &[Piece]) -> Build {
    let mut build = Build::default();
    let mut largest = 0;
    for (i, piece) in pieces.iter().enumerate() {
        if !PADDING.contains(&piece.kind) && build.weakest.map_or(true, |(_, c)| piece.chip < c) {
            build.weakest = Some((i, piece.chip));
        }
        if build.biggest.is_none() || piece.volume_ml > largest {
            build.biggest = Some(i);
            largest = piece.volume_ml;
        }
    }
    build
}

/// The odds that a part is lost. Every part of the weakest type shares them.
fn loss_odds(kind: &str, weakest: Option<&str>) -> u64 {
    if weakest == Some(kind) {
        2
    } else {
        8
    }
}

/// What became of the components of the weapon that broke in the last action.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Breakage {
    weapon: u64,
    parts: Vec<BrokenPart>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrokenPart {
    pub kind: String,
    /// Charges of a stack, otherwise one.
    pub count: u32,
    pub fate: PartFate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartFate {
    Destroyed,
    Dropped,
    Held,
}

impl Subsystem for Breakage {
    fn wave() -> u16 {
        gates::ITEMS_GUN_UPKEEP_WEAPONS
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(
            world
                .last_weapon_wear()
                .is_some_and(|e| e.destroyed && e.id == self.weapon),
            "broken parts without their broken weapon"
        );
        ensure!(
            world
                .last_weapon_wear()
                .is_some_and(|e| world.fragile(e.kind)),
            "broken parts of a weapon that stays whole"
        );
        ensure!(!self.parts.is_empty(), "broken weapon without parts");
        ensure!(
            self.parts
                .iter()
                .filter(|p| p.fate == PartFate::Held)
                .count()
                <= 1,
            "two held parts"
        );
        for part in &self.parts {
            let def = world
                .map()
                .catalog()
                .item_definition(&part.kind)
                .context("unknown broken part")?;
            ensure!(
                (1..=u32::from(u16::MAX)).contains(&part.count)
                    && (part.count == 1 || def.count_by_charges),
                "invalid number of broken parts"
            );
        }
        Ok(())
    }
}

impl World<'_> {
    fn weapon_reinforcement_enabled(&self) -> bool {
        self.in_wave(gates::ITEMS_GUN_UPKEEP_WEAPONS) && self.tailoring_enabled()
    }

    /// Whether this campaign can reinforce copies of this melee weapon.
    pub(in crate::world) fn can_reinforce_weapon(&self, kind: Item) -> bool {
        self.weapon_reinforcement_enabled() && self.map().catalog().weapon_reinforceable(kind)
    }

    /// A saved job can name a garment or a weapon.
    pub(super) fn can_reinforce_saved(&self, name: &str) -> bool {
        let data = self.map().catalog();
        data.item_definition(name).is_some_and(|def| {
            def.reinforceable
                && (matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR")
                    || data.item_kind(name).is_some_and(|kind| {
                        self.armor_stats(kind).is_some() || self.can_reinforce_weapon(kind)
                    }))
        })
    }

    /// Reinforcement is the next step of an undamaged melee weapon. A wearable
    /// weapon follows the garment rules.
    pub(in crate::world::items) fn weapon_adjustment(&self, id: u64) -> Option<Adjustment> {
        let kind = self.instance(id)?.kind;
        let fresh = self.items.batch(id)?.1.damage == 0 && !self.reinforced(id);
        (fresh
            && self.can_reinforce_weapon(kind)
            && self.armor_stats(kind).is_none()
            && self.weapon_durability(kind).is_some())
        .then_some(Adjustment::Reinforce)
    }

    /// repair_item_actor::can_use_tool, for the reinforcement of a weapon.
    pub(super) fn check_reinforcement_site(&self) -> Result<()> {
        ensure!(self.oxygen().is_none(), "you cannot do that under water");
        ensure!(!self.is_riding(), "you cannot do that while riding");
        ensure!(self.fine_vision() <= 4., "it is too dark to reinforce it");
        Ok(())
    }

    /// Whether this physical copy has its reinforcement.
    pub fn reinforced(&self, id: u64) -> bool {
        self.garment_reinforced(id)
    }

    /// A rusted item that lost its reinforcement has no damage yet.
    pub(in crate::world::items) fn lost_reinforcement(&self, id: u64, kind: Item) -> bool {
        let mut altered = self.items.alterations.get(&id).copied().unwrap_or_default();
        self.in_wave(gates::ITEMS_GUN_UPKEEP_WEAPONS) && !altered.reinforced && {
            altered = Alterations {
                reinforced: true,
                ..altered
            };
            self.valid_alterations(kind, 0, altered)
        }
    }

    /// Stats of a thing without a weapon profile that can be in the hand: a
    /// part that a broken weapon puts there, and an open vessel, which takes a
    /// liquid there. BN wields any item.
    pub(in crate::world) fn held_part(&self, kind: Item) -> Option<(WeaponStats, DurabilityStats)> {
        let data = self.map().catalog();
        let vessel = self.in_wave(gates::ITEMS_FILL_BUCKETS)
            && data.definition_for_item(kind).is_some_and(standing_vessel);
        if vessel {
            return data.plain_grip(kind);
        }
        self.in_wave(gates::ITEMS_GUN_UPKEEP_WEAPONS)
            .then(|| data.held_part(kind))?
    }

    fn fragile(&self, kind: Item) -> bool {
        self.item_definition(kind)
            .is_some_and(|d| d.flags.contains("FRAGILE_MELEE"))
    }

    /// Names of the inputs stored in any fragile weapon.
    pub(in crate::world::items) fn fragile_part_kinds(&self) -> Vec<String> {
        let mut names = Vec::new();
        if self.in_wave(gates::ITEMS_GUN_UPKEEP_WEAPONS) {
            // A weapon in cargo or on a parked map can come back and break.
            let parked = self.zones.parked.values();
            for (id, batch) in self
                .items
                .batches
                .iter()
                .chain(&self.items.cargo)
                .chain(parked.flat_map(|z| &z.ground.batches))
            {
                if let Some(history) = self.items.provenance.get(id) {
                    if self.fragile(batch.kind) {
                        history.kinds(&mut names);
                    }
                }
            }
        }
        names.into_iter().map(str::to_owned).collect()
    }

    /// The stored inputs that decide how a weapon wears and breaks.
    fn components(&self, id: u64, kind: Item) -> Option<&History> {
        (self.in_wave(gates::ITEMS_GUN_UPKEEP_WEAPONS) && self.fragile(kind))
            .then(|| self.items.provenance.get(&id))
            .flatten()
    }

    fn measure<'p>(&self, pieces: &'p [Vec<Part>]) -> Vec<Piece<'p>> {
        pieces
            .iter()
            .filter_map(|parts| {
                let kind = parts.first()?.kind.as_str();
                let def = self.map().catalog().item_definition(kind)?;
                let count = parts.iter().map(|p| p.count).sum::<u32>();
                Some(Piece {
                    kind,
                    chip: def.chip_resistance,
                    volume_ml: def.volume_for(u16::try_from(count).unwrap_or(u16::MAX)),
                })
            })
            .collect()
    }

    /// The wear odds of this copy. A crafted fragile weapon is as weak as its
    /// weakest component.
    pub fn instance_wear_chance(&self, id: u64) -> Option<u32> {
        let kind = self.instance(id)?.kind;
        let mut chip = self.weapon_durability(kind)?.chip_resistance;
        if let Some(history) = self.components(id, kind) {
            let pieces = history.pieces(self);
            if let Some((_, weakest)) = inspect(&self.measure(&pieces)).weakest {
                chip = weakest;
            }
        }
        self.melee_wear_chance(kind, chip)
    }

    /// The parts of the weapon that the last action broke.
    pub fn last_weapon_parts(&self) -> &[BrokenPart] {
        self.features
            .broken_weapon
            .as_ref()
            .map_or(&[], |b| &b.parts)
    }

    /// A melee wear event. A fragile weapon with stored inputs breaks into them.
    pub(in crate::world) fn break_weapon(&mut self, id: u64) -> Option<bool> {
        let kind = self.instance(id)?.kind;
        let pieces = self.components(id, kind).map(|h| h.pieces(self));
        let destroyed = self.damage_weapon(id)?;
        // Each wear event replaces the report of an earlier one.
        self.features.broken_weapon = None;
        if let Some(pieces) = pieces.filter(|_| destroyed) {
            let parts = self.scatter_parts(&pieces);
            if !parts.is_empty() {
                self.features.broken_weapon = Some(Box::new(Breakage { weapon: id, parts }));
            }
        }
        Some(destroyed)
    }

    /// A charge pack that is not stackable has no damage: a wear event takes
    /// one BN stack size of charges. False when that is the whole pack.
    pub(in crate::world::items) fn spend_worn_charge(&mut self, id: u64, kind: Item) -> bool {
        if !self.in_wave(gates::ITEMS_GUN_UPKEEP_WEAPONS) {
            return false;
        }
        let Some(def) = self
            .item_definition(kind)
            .filter(|d| d.count_by_charges && !d.stackable)
        else {
            return false;
        };
        let charges = self.items.portions.get(&id).copied();
        let charges = charges.unwrap_or(def.default_charges.max(1));
        let spent = def.stack_size.max(1);
        let Some(left) = u32::from(charges).checked_sub(spent).filter(|&n| n > 0) else {
            return false;
        };
        self.items.isolate(id);
        self.items.portions.insert(id, left as u16);
        true
    }

    /// BN removes a broken weapon's removable gunmods and spills its contents
    /// on the floor: the magazine and the built-in and irremovable mods. The
    /// rounds of an integral gun are not contents, so they are lost with the
    /// gun. No magazine can be wielded, so no broken one has rounds to spill.
    pub(in crate::world::items) fn spill_broken_weapon(&mut self, id: u64) {
        if !self.in_wave(gates::ITEMS_GUN_UPKEEP_WEAPONS) {
            return;
        }
        let Some(kind) = self.instance(id).map(|i| i.kind) else {
            return;
        };
        self.spill_factory_mods(kind);
        if let Some(mag) = self.items.ammo.installed.remove(&id) {
            self.drop_fitted(mag.id, mag.batch);
        }
        let mods = self.items.ammo.mods.remove(&id).unwrap_or_default();
        let data = self.map.catalog();
        let (kept, removed): (Vec<_>, Vec<_>) = mods.into_iter().partition(|m| {
            data.gun_mod_stats(m.batch.kind)
                .is_some_and(|s| s.permanent)
        });
        if !removed.is_empty() {
            // The removable mods leave with the weapon.
            self.items.ammo.mods.insert(id, removed);
        }
        for part in kept {
            self.drop_fitted(part.id, part.batch);
        }
    }

    /// CRT keeps the integral mods of a gun in its template, not as items.
    /// Make the ones that BN spills: the built-in and the irremovable.
    fn spill_factory_mods(&mut self, gun: Item) {
        let data = self.map.catalog();
        let Some(stats) = data.gun_stats(gun) else {
            return;
        };
        let built_in = &stats.mounts.built_in;
        let spilled: Vec<_> = data
            .integral_mods(gun)
            .filter(|&m| {
                built_in.iter().any(|id| data.item_kind(id) == Some(m))
                    || data.gun_mod_stats(m).is_some_and(|s| s.permanent)
            })
            .collect();
        let at = self.player;
        for part in spilled {
            // A limit of CRT can leave no room for one more item.
            if let Ok(id) = self.insert_items(part, 1, Some(at)) {
                self.settle_overflowing(at, &[id], false);
            }
        }
    }

    fn drop_fitted(&mut self, id: u64, mut batch: Batch) {
        let at = self.player;
        batch.position = Some(at);
        self.items.insert_batch(id, batch);
        self.settle_overflowing(at, &[id], false);
    }

    fn scatter_parts(&mut self, pieces: &[Vec<Part>]) -> Vec<BrokenPart> {
        let measured = self.measure(pieces);
        let build = inspect(&measured);
        let weakest = build.weakest.map(|(i, _)| measured[i].kind);
        let biggest = build.biggest.map(|i| measured[i].kind);
        let mut report = Vec::new();
        for parts in pieces {
            let Some(kind) = parts.first().map(|p| p.kind.clone()) else {
                continue;
            };
            let count = parts.iter().map(|p| p.count).sum();
            let odds = loss_odds(&kind, weakest);
            let fate = if self.wear_rolls.below(odds) == 0 {
                PartFate::Destroyed
            } else {
                self.place_piece(parts, biggest == Some(kind.as_str()))
            };
            report.push(BrokenPart { kind, count, fate });
        }
        report
    }

    /// Put one surviving BN item on the floor, or into the empty hand if it is
    /// of the largest type.
    fn place_piece(&mut self, parts: &[Part], big: bool) -> PartFate {
        // A limit can stop a stack halfway. Then no part of it remains.
        let before = self.items.clone();
        let at = self.player;
        let mut ids = Vec::new();
        for part in parts {
            if part.clone().drop_part(self, at, &mut ids).is_err() {
                self.items = before;
                return PartFate::Destroyed;
            }
        }
        let mut fate = PartFate::Dropped;
        if big && self.weapon().is_none() && !ids.is_empty() {
            if let Some(held) = self.hold_part(ids[0]) {
                fate = held;
                ids.remove(0);
            }
        }
        if !ids.is_empty() {
            let dropped = self.settle_overflowing(at, &ids, false);
            if fate == PartFate::Dropped && dropped == ItemDrop::Refused {
                fate = PartFate::Destroyed;
            }
        }
        fate
    }

    /// avatar::wield of a detached item. It costs no time, and BN loses a part
    /// that cannot be held. None sends the part to the floor, for a limit that
    /// only CRT has.
    fn hold_part(&mut self, id: u64) -> Option<PartFate> {
        let item = self.instance(id)?;
        // can_wield: a part that needs two hands, with only one for it.
        let arms = self.working_arms();
        if arms == 0 || (self.is_two_handed(id) && (arms < 2 || self.hands_restricted())) {
            self.dismiss_item(id);
            return Some(PartFate::Destroyed);
        }
        let at = item.position?;
        self.collect(item);
        match self.gear_change(id) {
            Outcome::Wielded(kind) => {
                // A refusal of the Lua item loses the part as well.
                #[cfg(feature = "lua")]
                if !self.allow_lua_item(Action::ToggleInstance(id)) {
                    self.dismiss_item(id);
                    return Some(PartFate::Destroyed);
                }
                self.toggle_instance(id);
                self.reset_aim();
                #[cfg(feature = "lua")]
                self.lua_part_wielded(id, kind);
                #[cfg(not(feature = "lua"))]
                let _ = kind;
                Some(PartFate::Held)
            }
            Outcome::NoStorage => {
                let count = self.instance(id)?.count;
                self.place_carried(id, count, at);
                None
            }
            _ => {
                self.dismiss_item(id);
                Some(PartFate::Destroyed)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(kind: &str, chip: u32, volume_ml: u64) -> Piece<'_> {
        Piece {
            kind,
            chip,
            volume_ml,
        }
    }

    /// A weapon that was parked or loaded on a vehicle can come back and
    /// break, so its stored parts stay part of the fingerprint. Move a
    /// crafted halberd into cargo and ask for the part kinds.
    #[test]
    fn parts_of_a_weapon_in_cargo_are_still_listed() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = crate::Catalog::load_for_mission(&root).unwrap();
        let spec: crate::MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["...."],"fill_ter":"t_floor"}))
                .unwrap();
        let at = crate::Point { x: 0, y: 0 };
        let mut w = World::new(spec.build(&data).unwrap(), at).unwrap();
        let beside = crate::Point { x: 1, y: 0 };
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(&data)).unwrap();
        w.enable_repair_outcomes(1).unwrap();
        for (name, count) in [("duct_tape", 100), ("blade", 1), ("stick_long", 1)] {
            w.place_item_by_id(beside, name, count).unwrap();
        }
        let recipes = data.recipe_catalog().unwrap();
        let id = w.craft(recipes, "makeshift_halberd", 1).unwrap().produced[0];
        let listed = w.fragile_part_kinds();
        assert!(listed.iter().any(|k| k == "duct_tape"), "{listed:?}");
        let batch = w.items.remove_batch(id).unwrap();
        w.items.cargo.insert(id, batch);
        assert_eq!(w.fragile_part_kinds(), listed);
    }

    /// The weakest part sets the wear odds and the largest goes to the hand.
    /// Check BN's strict comparisons, so the first of two equals wins, and
    /// that padding counts for size only.
    #[test]
    fn ties_keep_the_first_part_and_padding_is_never_weakest() {
        let pieces = [
            piece("rag", 1, 900),
            piece("blade", 6, 900),
            piece("tape", 6, 100),
        ];
        assert_eq!(
            inspect(&pieces),
            Build {
                weakest: Some((1, 6)),
                biggest: Some(0)
            }
        );
        assert_eq!(inspect(&[piece("fur", 1, 0)]).weakest, None);
        assert_eq!(inspect(&[]), Build::default());
        assert_eq!(loss_odds("tape", Some("tape")), 2);
        assert_eq!(loss_odds("blade", Some("tape")), 8);
    }
}
