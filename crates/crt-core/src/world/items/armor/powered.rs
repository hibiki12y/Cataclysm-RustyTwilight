//! Power armor: what may be worn together (BN `Character::can_wear` and
//! `can_takeoff`) and where a running piece takes its energy. Every query
//! here answers nothing before `gates::ITEMS_POWER_ARMOR`.

use super::{Item, World};
use crate::world::gates;
use crate::{ArmorProfile, ArmorStats, BodyPart, Side};

/// The bionics with BN's flag `BIONIC_ARMOR_INTERFACE` and their
/// `fuel_efficiency`: the joules of one charge are 1000 divided by it.
const INTERFACES: [(&str, u64); 2] = [
    ("bio_power_armor_interface_mkII", 4),
    ("bio_power_armor_interface", 2),
];
const EXO: &str = "POWERARMOR_EXO";
const EXTERNAL: &str = "POWERARMOR_EXTERNAL";
const PLATING: &str = "POWERARMOR_PLATING";
const MOD: &str = "POWERARMOR_MOD";
/// BN `MAX_WORN_PER_TYPE`.
const MOST_OF_A_TYPE: usize = 2;
const PARTS: usize = BodyPart::ALL.len() + 5;

/// Why BN does not let the survivor put a garment on or take it off.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WearDenial {
    OverGear,
    SecondExoskeleton,
    NeedsExoskeleton,
    ExternalOverExoskeleton,
    ExternalOverExternal,
    PlatingOverPlating,
    NothingToAttachTo,
    TooManyMods,
    UnderPowerArmor,
    OnlyOne,
    /// Other components still hang on the exoskeleton.
    ComponentsWorn,
}

/// The body parts, both hands, both feet and the mouth.
fn cover(a: ArmorStats) -> [bool; PARTS] {
    let mut out = [false; PARTS];
    for part in BodyPart::ALL {
        out[part as usize] = a.covers(part);
    }
    let n = BodyPart::ALL.len();
    for (at, side) in [Side::Left, Side::Right].into_iter().enumerate() {
        out[n + at] = a.covers_hand(side, None) || a.suit_contact[0];
        out[n + 2 + at] = a.covers_foot(side) || a.suit_contact[1];
    }
    out[n + 4] = a.covers_mouth();
    out
}

fn meet(a: [bool; PARTS], b: [bool; PARTS]) -> bool {
    a.into_iter().zip(b).any(|(a, b)| a && b)
}

impl World<'_> {
    /// Armor values of a power armor piece in a game that has its rules.
    pub(in crate::world) fn powered_armor(&self, item: Item) -> Option<(ArmorStats, ArmorProfile)> {
        if !self.in_wave(gates::ITEMS_POWER_ARMOR) {
            return None;
        }
        self.map.catalog().powered_armor(item)
    }

    fn gear_flag(&self, item: Item, flag: &str) -> bool {
        self.item_definition(item)
            .is_some_and(|d| d.flags.contains(flag))
    }

    fn power_piece(&self, item: Item) -> bool {
        [EXO, EXTERNAL, PLATING, MOD]
            .iter()
            .any(|flag| self.gear_flag(item, flag))
    }

    fn worn_gear(&self) -> impl Iterator<Item = (Item, [bool; PARTS])> + '_ {
        self.worn_armor_ids().filter_map(|id| {
            let kind = self.instance(id)?.kind;
            Some((kind, cover(self.armor_stats(kind)?)))
        })
    }

    /// BN `Character::can_wear`, its part about power armor.
    pub(in crate::world) fn wear_denial_of(&self, kind: Item) -> Option<WearDenial> {
        use WearDenial as No;
        if !self.in_wave(gates::ITEMS_POWER_ARMOR) {
            return None;
        }
        let new = cover(self.armor_stats(kind)?);
        let worn: Vec<_> = self.worn_gear().collect();
        let has = |item, flag| self.gear_flag(item, flag);
        let exo = worn.iter().any(|&(old, _)| has(old, EXO));
        let armored = exo
            || worn
                .iter()
                .any(|&(old, parts)| self.power_piece(old) && parts[BodyPart::Head as usize]);
        if !self.power_piece(kind) {
            let blocked = armored
                && !has(kind, "POWERARMOR_COMPATIBLE")
                && worn.iter().any(|&(_, parts)| meet(parts, new));
            return blocked.then_some(No::UnderPowerArmor);
        }
        for &(old, parts) in &worn {
            if meet(parts, new) && !has(old, "POWERARMOR_COMPATIBLE") && !self.power_piece(old) {
                return Some(No::OverGear);
            }
            if has(old, EXO) && has(kind, EXO) {
                return Some(No::SecondExoskeleton);
            }
        }
        if !has(kind, EXO) && !armored {
            return Some(No::NeedsExoskeleton);
        }
        let over = |flag| {
            worn.iter()
                .any(|&(old, parts)| has(old, flag) && meet(parts, new))
        };
        if has(kind, EXTERNAL) && !has(kind, PLATING) {
            if over(EXO) {
                return Some(No::ExternalOverExoskeleton);
            }
            if over(EXTERNAL) {
                return Some(No::ExternalOverExternal);
            }
        }
        if has(kind, PLATING) && over(PLATING) {
            return Some(No::PlatingOverPlating);
        }
        if has(kind, MOD) {
            for at in (0..PARTS).filter(|&at| new[at]) {
                let holds = |old| (has(old, EXO) || has(old, EXTERNAL)) && !has(old, PLATING);
                if !worn.iter().any(|&(old, parts)| parts[at] && holds(old)) {
                    return Some(No::NothingToAttachTo);
                }
                let mods = worn
                    .iter()
                    .filter(|&&(old, parts)| parts[at] && has(old, MOD))
                    .count();
                if mods >= if at == BodyPart::Torso as usize { 3 } else { 2 } {
                    return Some(No::TooManyMods);
                }
            }
        }
        let same = worn.iter().filter(|&&(old, _)| old == kind).count();
        (same >= MOST_OF_A_TYPE || same > 0 && has(kind, "ONLY_ONE")).then_some(No::OnlyOne)
    }

    /// Why the carried item `id` cannot go on, or the worn one cannot come
    /// off.
    pub fn wear_denial(&self, id: u64) -> Option<WearDenial> {
        let it = self.instance(id)?;
        if !it.equipped {
            return self.wear_denial_of(it.kind);
        }
        if !self.in_wave(gates::ITEMS_POWER_ARMOR) || !self.gear_flag(it.kind, EXO) {
            return None;
        }
        let depends = self.worn_armor_ids().any(|other| {
            other != id
                && self.instance(other).is_some_and(|o| {
                    [EXTERNAL, PLATING, MOD]
                        .iter()
                        .any(|flag| self.gear_flag(o.kind, flag))
                })
        });
        depends.then_some(WearDenial::ComponentsWorn)
    }

    pub(in crate::world) fn power_armor_blocks(&self, id: u64, equipped: bool) -> bool {
        self.instance(id).is_some_and(|it| it.equipped == equipped)
            && self.wear_denial(id).is_some()
    }

    /// Whether a running item of this type draws on the interface or a UPS
    /// instead of a cell of its own.
    pub(in crate::world) fn externally_powered(&self, kind: Item) -> bool {
        self.in_wave(gates::ITEMS_POWER_ARMOR)
            && self.power_piece(kind)
            && self.tool_capacity_of(kind) == 0
    }

    fn tool_capacity_of(&self, kind: Item) -> u32 {
        self.item_definition(kind).map_or(0, |d| d.tool_capacity)
    }

    pub(in crate::world) fn tool_externally_powered(&self, id: u64) -> bool {
        self.tool_kind(id)
            .is_some_and(|kind| self.externally_powered(kind))
    }

    /// The efficiency of the best interface that is switched on.
    fn interface(&self) -> Option<u64> {
        let mut on = INTERFACES.iter().filter(|(id, _)| self.bionic_active(id));
        on.next().map(|&(_, efficiency)| efficiency)
    }

    /// The charges that a power armor piece could draw now (BN
    /// `set_transform_iuse::use`). None for every other item.
    pub(in crate::world) fn armor_power(&self, kind: Item) -> Option<u32> {
        if !self.externally_powered(kind) {
            return None;
        }
        if self.interface().is_some() {
            // BN asks only for some power behind the interface.
            return Some(if self.bionic_power_j() > 0 {
                u32::MAX
            } else {
                0
            });
        }
        Some(self.available_ups_charges())
    }

    /// All of `charges` from the interface, else all from a UPS.
    fn pay_armor(&mut self, kind: Item, charges: u32) -> bool {
        if let Some(efficiency) = self.interface() {
            let joules = u64::from(charges) * 1000 / efficiency;
            if self.bionic_power_j() >= joules {
                self.drain_bionic_power_j(joules);
                return true;
            }
        }
        if !self.gear_flag(kind, "USE_UPS") || self.available_ups_charges() < charges {
            return false;
        }
        self.spend_ups_charges(charges) == charges
    }

    /// The seconds `from + 1..=to` of the running pieces. One without energy
    /// goes back to its off form, and a main piece takes its set with it.
    pub(in crate::world) fn tick_powered_armor(&mut self, from: u64, to: u64) {
        if !self.in_wave(gates::ITEMS_POWER_ARMOR) {
            return;
        }
        let ids: Vec<_> = self
            .items
            .native
            .ids_running()
            .filter(|&id| self.tool_externally_powered(id))
            .collect();
        if ids.is_empty() {
            return;
        }
        for second in from + 1..=to {
            for &id in &ids {
                if !self.tool_running(id) {
                    continue;
                }
                let (Some(kind), Some(drain)) = (self.tool_kind(id), self.drain_of(id)) else {
                    continue;
                };
                let used = self.item_state(id).and_then(|s| s.running).unwrap_or(0);
                let (due, rest) = drain.due(used, 1);
                let carried = self.instance(id).is_some_and(|it| it.position.is_none());
                let due = u32::try_from(due).unwrap_or(u32::MAX);
                if due > 0 && !(carried && self.pay_armor(kind, due)) {
                    self.stop_tool(id, second, crate::ToolStop::Empty);
                } else {
                    self.set_running(id, Some(rest));
                }
            }
        }
    }
}
