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
    /// Shoes are on, and this would go over or under them.
    Footwear,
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

    pub(in crate::world) fn power_piece(&self, item: Item) -> bool {
        [EXO, EXTERNAL, PLATING, MOD]
            .iter()
            .any(|flag| self.gear_flag(item, flag))
    }

    /// BN `Character::is_wearing_shoes` for one of the worn garments: whether
    /// it is footwear on a foot that the new item also covers, and stays on.
    fn shoe_in_the_way(&self, old: Item, kind: Item, new: ArmorStats) -> bool {
        const NOT_SHOES: [&str; 5] = ["BELTED", "PERSONAL", "AURA", "SEMITANGIBLE", "SKINTIGHT"];
        let Some(on) = self.armor_stats(old) else {
            return false;
        };
        !NOT_SHOES.iter().any(|flag| self.gear_flag(old, flag))
            && [Side::Left, Side::Right]
                .into_iter()
                .any(|side| on.covers_foot(side) && new.covers_foot(side))
            // Before the layer penalty CRT takes the old pair off by itself.
            && (self.layer_penalties_enabled() || !self.garments_clash(old, kind, new))
    }

    fn shoes_refuse(&self, kind: Item, worn: &[Item]) -> bool {
        let goes_over = self.gear_flag(kind, "OVERSIZE") && self.gear_flag(kind, "OUTER");
        let free = [
            "SKINTIGHT",
            "BELTED",
            "PERSONAL",
            "AURA",
            "SEMITANGIBLE",
            PLATING,
        ];
        !goes_over
            && !free.iter().any(|flag| self.gear_flag(kind, flag))
            && self
                .armor_stats(kind)
                .is_some_and(|new| worn.iter().any(|&old| self.shoe_in_the_way(old, kind, new)))
    }

    /// Instance-aware version of BN `Character::can_wear`, handling firearms
    /// made wearable by an `IS_ARMOR` gunmod and worn slung weapons.
    pub(in crate::world) fn wear_denial_for(&self, id: u64, kind: Item) -> Option<WearDenial> {
        use WearDenial as No;
        let worn_ids: Vec<(u64, Item)> = self
            .worn_armor_ids()
            .filter_map(|old| Some((old, self.instance(old)?.kind)))
            .collect();
        let sling = self.sling_armor(id).is_some();
        if self.worn_plainly(kind) || sling || self.layer_penalties_enabled() {
            let same = worn_ids.iter().filter(|&&(_, old)| old == kind).count();
            if same >= MOST_OF_A_TYPE || same > 0 && self.instance_has_flag(id, "ONLY_ONE") {
                return Some(No::OnlyOne);
            }
        }
        if !self.in_wave(gates::ITEMS_POWER_ARMOR) {
            return None;
        }
        if self.instance_has_flag(id, "EXOSUIT")
            && worn_ids
                .iter()
                .any(|&(_, old)| self.gear_flag(old, "EXOSUIT"))
        {
            return Some(No::SecondExoskeleton);
        }
        let new = cover(self.armor_instance_stats(id)?);
        let worn: Vec<_> = worn_ids
            .iter()
            .filter_map(|&(old_id, old)| {
                Some((old_id, old, cover(self.armor_instance_stats(old_id)?)))
            })
            .collect();
        let has_old = |old_id, flag| self.instance_has_flag(old_id, flag);
        let exo = worn.iter().any(|&(old_id, _, _)| has_old(old_id, EXO));
        let armored = exo
            || worn
                .iter()
                .any(|&(_, old, parts)| self.power_piece(old) && parts[BodyPart::Head as usize]);
        if !self.power_piece(kind) {
            let blocked = armored
                && !self.instance_has_flag(id, "POWERARMOR_COMPATIBLE")
                && worn.iter().any(|&(_, _, parts)| meet(parts, new));
            if blocked {
                return Some(No::UnderPowerArmor);
            }
            let olds: Vec<_> = worn.iter().map(|&(_, old, _)| old).collect();
            return self.shoes_refuse(kind, &olds).then_some(No::Footwear);
        }
        for &(old_id, old, parts) in &worn {
            if meet(parts, new)
                && !has_old(old_id, "POWERARMOR_COMPATIBLE")
                && !self.power_piece(old)
            {
                return Some(No::OverGear);
            }
            if has_old(old_id, EXO) && self.instance_has_flag(id, EXO) {
                return Some(No::SecondExoskeleton);
            }
        }
        let worn_kinds: Vec<_> = worn_ids.into_iter().map(|(_, old)| old).collect();
        self.wear_denial_over(kind, &worn_kinds)
    }

    /// The same for anyone who wears `worn`.
    pub(in crate::world) fn wear_denial_over(
        &self,
        kind: Item,
        worn: &[Item],
    ) -> Option<WearDenial> {
        use WearDenial as No;
        // BN `MAX_WORN_PER_TYPE`, for pieces that no layer rule limits.
        if self.worn_plainly(kind) || self.layer_penalties_enabled() {
            let same = worn.iter().filter(|&&old| old == kind).count();
            if same >= MOST_OF_A_TYPE || same > 0 && self.gear_flag(kind, "ONLY_ONE") {
                return Some(No::OnlyOne);
            }
        }
        if !self.in_wave(gates::ITEMS_POWER_ARMOR) {
            return None;
        }
        if self.gear_flag(kind, "EXOSUIT") && worn.iter().any(|&old| self.gear_flag(old, "EXOSUIT"))
        {
            return Some(No::SecondExoskeleton);
        }
        let new = cover(self.armor_stats(kind)?);
        let worn: Vec<_> = worn
            .iter()
            .filter_map(|&old| Some((old, cover(self.armor_stats(old)?))))
            .collect();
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
            if blocked {
                return Some(No::UnderPowerArmor);
            }
            let olds: Vec<_> = worn.iter().map(|&(old, _)| old).collect();
            return self.shoes_refuse(kind, &olds).then_some(No::Footwear);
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
        let olds: Vec<_> = worn.iter().map(|&(old, _)| old).collect();
        if self.shoes_refuse(kind, &olds) {
            return Some(No::Footwear);
        }
        let same = worn.iter().filter(|&&(old, _)| old == kind).count();
        (same >= MOST_OF_A_TYPE || same > 0 && has(kind, "ONLY_ONE")).then_some(No::OnlyOne)
    }

    /// Why the carried or wielded item `id` cannot go on, or the worn one
    /// cannot come off.
    pub fn wear_denial(&self, id: u64) -> Option<WearDenial> {
        let it = self.instance(id)?;
        if !self.worn_armor_ids().any(|worn| worn == id) {
            return self.wear_denial_for(id, it.kind);
        }
        let others = self.worn_armor_ids().filter(|&other| other != id);
        let others = others.filter_map(|other| Some(self.instance(other)?.kind));
        self.holds_components(it.kind, others)
            .then_some(WearDenial::ComponentsWorn)
    }

    /// Whether `kind` is an exoskeleton that some of `others` hang on.
    pub(in crate::world) fn holds_components(
        &self,
        kind: Item,
        mut others: impl Iterator<Item = Item>,
    ) -> bool {
        self.in_wave(gates::ITEMS_POWER_ARMOR)
            && self.gear_flag(kind, EXO)
            && others.any(|other| {
                [EXTERNAL, PLATING, MOD]
                    .iter()
                    .any(|flag| self.gear_flag(other, flag))
            })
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
