//! Power armor: what may be worn together (BN `Character::can_wear` and
//! `can_takeoff`) and where a running piece takes its energy. Every query
//! here answers nothing before `gates::ITEMS_POWER_ARMOR`.

use super::{Item, World};
use crate::catalog::ARMOR_PLATE;
use crate::world::gates;
use crate::{ArmorProfile, ArmorStats, BodyPart, ItemInstance, Side};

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
    /// An armor plate goes into a worn plate carrier.
    NoPlateCarrier,
    PlateCarrierFull,
    /// A plate is still in the carrier.
    PlatesWorn,
    /// Something else already takes the hand that this needs.
    HandsTaken,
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
        if !self.in_wave(gates::ITEMS_POWER_ARMOR) || self.never_worn(item) {
            return None;
        }
        self.map.catalog().powered_armor(item)
    }

    /// Whether this game is older than the clothes of BN that are no clothes
    /// by their type.
    pub(super) fn never_worn(&self, item: Item) -> bool {
        !self.in_wave(gates::ITEMS_WORN_SUPPLIES)
            && self.item_definition(item).is_some_and(|d| d.worn_supply)
    }

    /// Whether a worn thing is still at hand like those of the bag: a rope
    /// around the body, a belt of ammunition.
    pub(in crate::world) fn worn_at_hand(&self, it: &ItemInstance) -> bool {
        it.equipped
            && self.items.weapon != Some(it.id)
            && self.in_wave(gates::ITEMS_WORN_SUPPLIES)
            && self.item_definition(it.kind).is_some_and(|d| d.worn_supply)
    }

    pub(super) fn gear_flag(&self, item: Item, flag: &str) -> bool {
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

    /// The last hand check of BN `Character::can_wear`. A shield still takes the
    /// place of another one, and has its own rule about the weapon.
    fn hand_refused(&self, id: u64, kind: Item) -> bool {
        if !self.in_wave(gates::ITEMS_WORN_SUPPLIES) || !self.hinders_hands(id) {
            return false;
        }
        if self.is_shield(kind) {
            let shield = self.shield_instance();
            return self.hinders_hands_without(shield);
        }
        let weapon = self.weapon_instance().filter(|&held| held != id);
        self.hinders_hands_without(Some(id)) || weapon.is_some_and(|held| self.is_two_handed(held))
    }

    /// The slots of BN `Character::can_wear`: each worn carrier has room for
    /// its plates, and the worn plates use it up.
    fn plate_refused(&self, kind: Item, worn: &[Item]) -> Option<WearDenial> {
        if !self.in_wave(gates::ITEMS_ARMOR_PLATES) || !self.gear_flag(kind, ARMOR_PLATE) {
            return None;
        }
        let definitions = worn.iter().filter_map(|&old| self.item_definition(old));
        let room: usize = definitions.map(|def| usize::from(def.plate_slots)).sum();
        let plates = worn.iter().filter(|&&old| self.gear_flag(old, ARMOR_PLATE));
        match plates.count() {
            used if used < room => None,
            0 => Some(WearDenial::NoPlateCarrier),
            _ => Some(WearDenial::PlateCarrierFull),
        }
    }

    /// Whether a new survivor has no place for this plate.
    pub(in crate::world) fn lacks_plate_room(&self, kind: Item) -> bool {
        let worn = self.worn_armor_ids();
        let worn: Vec<_> = worn
            .filter_map(|id| Some(self.instance(id)?.kind))
            .collect();
        self.plate_refused(kind, &worn).is_some()
    }

    /// BN `Character::can_wear`, its part about power armor. The flags of a
    /// gun on a strap come from its parts.
    pub(in crate::world) fn wear_denial_for(&self, id: u64, kind: Item) -> Option<WearDenial> {
        use WearDenial as No;
        let worn: Vec<_> = self
            .worn_armor_ids()
            .filter_map(|old| Some((old, self.instance(old)?.kind)))
            .collect();
        let kinds: Vec<_> = worn.iter().map(|&(_, old)| old).collect();
        if self.hand_refused(id, kind) {
            return Some(No::HandsTaken);
        }
        let powered = self.in_wave(gates::ITEMS_POWER_ARMOR);
        let fits = |id| self.instance_has_flag(id, "POWERARMOR_COMPATIBLE");
        let sling = |id| self.sling_armor(id).map(|(stats, _)| cover(stats));
        let Some(new) = sling(id) else {
            let new = self.armor_stats(kind).map(cover);
            let over = |&(old, _): &(u64, Item)| {
                !fits(old) && sling(old).zip(new).is_some_and(|(on, new)| meet(on, new))
            };
            return if powered && self.power_piece(kind) && worn.iter().any(over) {
                Some(No::OverGear)
            } else {
                self.wear_denial_over(kind, &kinds)
            };
        };
        let same = kinds.iter().filter(|&&old| old == kind).count();
        if same >= MOST_OF_A_TYPE || same > 0 && self.instance_has_flag(id, "ONLY_ONE") {
            return Some(No::OnlyOne);
        }
        let on: Vec<_> = kinds
            .iter()
            .filter_map(|&old| Some((old, cover(self.armor_stats(old)?))))
            .collect();
        let armored = on.iter().any(|&(old, parts)| {
            self.gear_flag(old, EXO) || self.power_piece(old) && parts[BodyPart::Head as usize]
        });
        (powered && armored && !fits(id) && on.iter().any(|&(_, parts)| meet(parts, new)))
            .then_some(No::UnderPowerArmor)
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
        if let Some(why) = self.plate_refused(kind, worn) {
            return Some(why);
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
        if !it.equipped || self.uses_held(id) {
            return self.wear_denial_for(id, it.kind);
        }
        let others = self.worn_armor_ids().filter(|&other| other != id);
        let others = others.filter_map(|other| Some(self.instance(other)?.kind));
        self.takeoff_denial(it.kind, others)
    }

    /// BN `Character::can_takeoff`: an exoskeleton stays while some of `others`
    /// hang on it, and a carrier while a plate is worn.
    pub(in crate::world) fn takeoff_denial(
        &self,
        kind: Item,
        mut others: impl Iterator<Item = Item>,
    ) -> Option<WearDenial> {
        let carrier = self
            .item_definition(kind)
            .is_some_and(|def| def.plate_slots > 0);
        if carrier && self.in_wave(gates::ITEMS_ARMOR_PLATES) {
            return others
                .any(|other| self.gear_flag(other, ARMOR_PLATE))
                .then_some(WearDenial::PlatesWorn);
        }
        let hangs = |other| {
            [EXTERNAL, PLATING, MOD]
                .iter()
                .any(|flag| self.gear_flag(other, flag))
        };
        (self.in_wave(gates::ITEMS_POWER_ARMOR) && self.gear_flag(kind, EXO) && others.any(hangs))
            .then_some(WearDenial::ComponentsWorn)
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
