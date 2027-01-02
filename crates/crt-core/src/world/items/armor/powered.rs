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
    /// Something else already takes the hand that this needs, or fewer than two arms work.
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

    /// The hand checks of BN `Character::can_wear`: a `RESTRICT_HANDS` item
    /// needs two working arms; a shield still takes the place of another one,
    /// and has its own rule about the weapon.
    fn hand_refused(&self, id: u64, kind: Item) -> bool {
        if !self.in_wave(gates::ITEMS_WORN_SUPPLIES) || !self.hinders_hands(id) {
            return false;
        }
        if self.in_wave(gates::ITEMS_RESTRICT_HANDS_ARMS) && self.working_arms() < 2 {
            return true;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::data, Action, Calendar, Cell, Map, Outcome, PickupGear, Point, Survivor,
        Wave,
    };

    const START: Point = Point { x: 1, y: 1 };
    const AT: Point = Point { x: 2, y: 1 };

    fn start(wave: Wave) -> World<'static> {
        let data = data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data, 6, 4, vec![floor; 24]);
        let mut w = World::new(map, START).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w
    }

    fn take(w: &mut World, id: &str) -> u64 {
        let item = w.place_single_by_id(AT, id).unwrap();
        let out = w.apply(Action::Pickup(item));
        assert!(
            w.instance(item).unwrap().position.is_none(),
            "{id}: {out:?}"
        );
        item
    }

    /// What: `RESTRICT_HANDS` wearables require two working arms (`working_arms() >= 2`),
    /// while non-`RESTRICT_HANDS` forearm shields and taking off already-worn items remain allowed.
    /// Why: BN `Character::can_wear` refuses any `RESTRICT_HANDS` garment when `!has_two_arms()`,
    /// preventing shields or briefcases from being worn with a fractured or disabled arm.
    /// How: test `shield_wooden`, `briefcase`, `hide_bag`, and `briefcase_smg` with healthy arms,
    /// fractured `arm_l`/`arm_r`, at the 1/8 HP threshold, via ground wear and wear-from-hand,
    /// plus `shield_targe_wooden` and removing/reloading an already-worn shield after injury.
    #[test]
    fn restrict_hands_wearables_require_two_working_arms() {
        let items = ["shield_wooden", "briefcase", "hide_bag", "briefcase_smg"];

        // Healthy survivor (2 working arms) equips every RESTRICT_HANDS wearable cleanly.
        for id in items {
            let mut w = start(Wave::CURRENT);
            assert_eq!(w.working_arms(), 2);
            let item = take(&mut w, id);
            assert_eq!(w.wear_denial(item), None, "{id}");
            let action = w.dressing(item);
            let out = w.apply(action);
            assert!(matches!(out, Outcome::Worn(_)), "{id}: {out:?}");
            assert!(w.worn_armor_ids().any(|worn| worn == item), "{id}");
        }

        // Fracturing either arm (1 working arm) refuses every RESTRICT_HANDS wearable.
        for broken in [BodyPart::ArmL, BodyPart::ArmR] {
            for id in items {
                let mut w = start(Wave::CURRENT);
                w.injure(broken, 100).unwrap();
                assert_eq!(w.working_arms(), 1);
                let ground = w.place_single_by_id(AT, id).unwrap();
                assert_eq!(
                    w.wear_denial(ground),
                    Some(WearDenial::HandsTaken),
                    "{broken:?} ground {id}"
                );
                assert_eq!(
                    w.pickup_equip_preview(ground, PickupGear::Wear),
                    Outcome::Blocked,
                    "{broken:?} ground wear {id}"
                );
                let pickup = w.apply(Action::Pickup(ground));
                assert!(
                    w.instance(ground).unwrap().position.is_none(),
                    "{broken:?} pickup {id}: {pickup:?}"
                );
                assert_eq!(
                    w.wear_denial(ground),
                    Some(WearDenial::HandsTaken),
                    "{broken:?} carried {id}"
                );
                let action = w.dressing(ground);
                assert_eq!(w.apply(action), Outcome::Blocked, "{broken:?} {id}");
                assert_eq!(w.worn_armor_ids().count(), 0, "{broken:?} {id}");
                assert_eq!(w.shield_instance(), None, "{broken:?} {id}");
            }
        }

        // Wielding a RESTRICT_HANDS armor first cannot bypass the check via Action::Wear.
        for id in ["shield_wooden", "briefcase"] {
            let mut w = start(Wave::CURRENT);
            w.injure(BodyPart::ArmL, 100).unwrap();
            let item = take(&mut w, id);
            assert!(matches!(w.apply(Action::Wield(item)), Outcome::Wielded(_)));
            assert_eq!(w.wear_denial(item), Some(WearDenial::HandsTaken), "{id}");
            assert_eq!(w.apply(Action::Wear(item)), Outcome::Blocked, "{id}");
            assert_eq!(w.worn_armor_ids().count(), 0, "{id}");
        }

        // Exact BN is_limb_disabled boundary (hp <= max_hp / 8).
        let mut threshold = start(Wave::CURRENT);
        let max_hp = threshold.injuries().unwrap().part(BodyPart::ArmL).max_hp;
        threshold
            .injure(BodyPart::ArmL, max_hp - max_hp / 8 - 1)
            .unwrap();
        assert_eq!(threshold.working_arms(), 2);
        let mut above = threshold.clone();
        let shield_ok = take(&mut above, "shield_wooden");
        assert_eq!(above.wear_denial(shield_ok), None);
        assert!(matches!(
            above.apply(Action::ToggleInstance(shield_ok)),
            Outcome::Worn(_)
        ));
        threshold.injure(BodyPart::ArmL, 1).unwrap();
        assert_eq!(threshold.working_arms(), 1);
        let shield_no = take(&mut threshold, "shield_wooden");
        assert_eq!(
            threshold.wear_denial(shield_no),
            Some(WearDenial::HandsTaken)
        );
        assert_eq!(
            threshold.apply(Action::ToggleInstance(shield_no)),
            Outcome::Blocked
        );

        // A forearm targe without RESTRICT_HANDS still equips with one working arm.
        let mut targe_world = start(Wave::CURRENT);
        targe_world.injure(BodyPart::ArmL, 100).unwrap();
        assert_eq!(targe_world.working_arms(), 1);
        let targe = take(&mut targe_world, "shield_targe_wooden");
        assert_eq!(targe_world.wear_denial(targe), None);
        assert!(matches!(
            targe_world.apply(Action::ToggleInstance(targe)),
            Outcome::Worn(_)
        ));

        // An already-worn shield can still be saved/reloaded and removed after an arm breaks.
        let mut worn_then_broken = start(Wave::CURRENT);
        let shield = take(&mut worn_then_broken, "shield_wooden");
        assert!(matches!(
            worn_then_broken.apply(Action::ToggleInstance(shield)),
            Outcome::Worn(_)
        ));
        worn_then_broken.injure(BodyPart::ArmL, 100).unwrap();
        assert_eq!(worn_then_broken.working_arms(), 1);
        let snap = worn_then_broken.snapshot().unwrap();
        let mut restored = start(Wave::CURRENT);
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert_eq!(restored.shield_instance(), Some(shield));
        assert_eq!(restored.wear_denial(shield), None);
        assert!(matches!(
            restored.apply(Action::ToggleInstance(shield)),
            Outcome::Removed(_)
        ));
    }

    /// What: activating `SHELL2` (0 working arms) refuses `RESTRICT_HANDS` wearables,
    /// while inactive `SHELL2` (2 working arms) still permits them.
    /// Why: BN `get_working_arm_count()` returns 0 when `SHELL2` is active, so `has_two_arms()`
    /// is false and `RESTRICT_HANDS` items must not be worn inside the shell.
    /// How: enable `SHELL2`, verify healthy equip before activation, then activate `SHELL2`
    /// and verify `shield_wooden`, `briefcase`, and `briefcase_smg` are refused.
    #[test]
    fn restrict_hands_wearables_refused_while_shell2_active() {
        for id in ["shield_wooden", "briefcase", "briefcase_smg"] {
            let mut w = start(Wave::CURRENT);
            w.enable_mutations(&["SHELL2"]).unwrap();
            w.enable_mutation_progression().unwrap();
            w.enable_mutation_powers().unwrap();
            assert_eq!(w.working_arms(), 2);
            let item = take(&mut w, id);

            // Inactive SHELL2 still has two working arms and equips cleanly.
            let mut inactive = w.clone();
            assert_eq!(inactive.wear_denial(item), None, "inactive {id}");
            let action = inactive.dressing(item);
            assert!(
                matches!(inactive.apply(action), Outcome::Worn(_)),
                "inactive {id}"
            );

            // Active SHELL2 drops working arms to 0 and refuses wearing.
            w.use_mutation("SHELL2").unwrap();
            assert_eq!(w.working_arms(), 0);
            assert_eq!(
                w.wear_denial(item),
                Some(WearDenial::HandsTaken),
                "active {id}"
            );
            let action = w.dressing(item);
            assert_eq!(w.apply(action), Outcome::Blocked, "active {id}");
            assert_eq!(w.worn_armor_ids().count(), 0, "active {id}");
            assert_eq!(w.shield_instance(), None, "active {id}");
        }
    }

    /// What: games on wave 0.284.0 keep legacy replay behavior for `RESTRICT_HANDS` wearables.
    /// Why: saves recorded before the working-arms gate must replay without diverging.
    /// How: fracture `arm_l` in wave 0.284.0 and verify `shield_wooden` and `briefcase` still equip.
    #[test]
    fn restrict_hands_arm_check_is_wave_gated_for_older_saves() {
        let old_wave = Wave::of_release("0.284.0").unwrap();
        for id in ["shield_wooden", "briefcase"] {
            let mut w = start(old_wave);
            w.injure(BodyPart::ArmL, 100).unwrap();
            assert_eq!(w.working_arms(), 1);
            let item = take(&mut w, id);
            assert_eq!(w.wear_denial(item), None, "{id}");
            assert!(matches!(
                w.apply(Action::ToggleInstance(item)),
                Outcome::Worn(_)
            ));
        }
    }
}
