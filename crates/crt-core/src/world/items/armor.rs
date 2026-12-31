//! Clothing, gloves and a shield retain distinct physical identities. Only the
//! shield has a chosen side, which is discarded when the shield comes off.

mod burden;
mod layers;
mod powered;
mod stacking;

pub use powered::WearDenial;

use super::{Item, ItemInstance, Outcome, World};
use crate::catalog::ARMOR_PLATE;
use crate::crafting::GarmentSize;
use crate::world::gates;
use crate::{
    ArmorLayer, ArmorProfile, ArmorStats, BodyPart, BodySite, CoverPart, Side, SplitArmor,
};

#[derive(Clone, Debug, Default)]
pub(in crate::world) struct Worn {
    /// Clothing and shield in dressing order for ties on a blocking layer.
    /// Layered gloves also live here in current worlds and BN imports.
    layers: Vec<u64>,
    /// The single glove slot for games before layered gloves.
    gloves: Option<u64>,
    shield: Option<(u64, Side)>,
    /// Splints and their limbs. They are no armor.
    splints: Vec<(u64, BodyPart)>,
    /// Order of the armor, inner first, after the player changed it. Empty
    /// while the order of the layers holds.
    order: Vec<u64>,
}

impl Worn {
    fn shield_id(&self) -> Option<u64> {
        self.shield.map(|(id, _)| id)
    }

    fn shield_index(&self) -> usize {
        self.shield_id()
            .and_then(|id| self.layers.iter().position(|&old| old == id))
            .unwrap_or(self.layers.len())
    }

    fn clothing(&self) -> impl DoubleEndedIterator<Item = u64> + '_ {
        self.layers
            .iter()
            .copied()
            .filter(|&id| Some(id) != self.shield_id())
    }

    /// Everything that is worn.
    pub(in crate::world) fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.armor().chain(self.splints.iter().map(|&(id, _)| id))
    }

    /// The worn armor, without the splints.
    fn armor(&self) -> impl Iterator<Item = u64> + '_ {
        let (inner, outer) = self.layers.split_at(self.shield_index());
        inner
            .iter()
            .copied()
            .chain(self.gloves)
            .chain(outer.iter().copied())
    }

    pub(super) fn remove(&mut self, id: u64) {
        self.order.retain(|&old| old != id);
        self.layers.retain(|&old| old != id);
        self.splints.retain(|&(old, _)| old != id);
        if self.gloves == Some(id) {
            self.gloves = None;
        } else if self.shield.is_some_and(|(shield, _)| shield == id) {
            self.shield = None;
        }
    }

    pub(in crate::world) fn splints(&self) -> &[(u64, BodyPart)] {
        &self.splints
    }

    pub(in crate::world) fn order(&self) -> &[u64] {
        &self.order
    }

    pub(super) fn set_order(&mut self, order: Vec<u64>) {
        self.order = order;
    }

    pub(in crate::world) fn splinted_with(&self, id: u64, limb: BodyPart) -> Self {
        let mut next = self.clone();
        next.splints.push((id, limb));
        next
    }

    pub(super) fn take_splints(&mut self) -> Vec<(u64, BodyPart)> {
        std::mem::take(&mut self.splints)
    }

    pub(super) fn set_splints(&mut self, splints: Vec<(u64, BodyPart)>) {
        self.splints = splints;
    }

    pub(super) fn without(&self, id: u64) -> Self {
        let mut next = self.clone();
        next.remove(id);
        next
    }
}

fn arm(side: Side) -> BodyPart {
    match side {
        Side::Left => BodyPart::ArmL,
        Side::Right => BodyPart::ArmR,
    }
}

impl World<'_> {
    /// Whether `IS_ARMOR` gunmods (`shoulder_strap`, `pistol_lanyard`,
    /// `belt_clip`) can be installed and make their firearm wearable.
    pub fn gun_slings_enabled(&self) -> bool {
        self.in_wave(gates::ITEMS_GUN_SLINGS)
    }

    /// BN `item::has_flag`: check the item's own type flags, plus inherited
    /// flags from non-gun gunmods when `ITEMS_GUN_SLINGS` is active.
    pub(in crate::world) fn instance_has_flag(&self, id: u64, flag: &str) -> bool {
        let Some(it) = self.stored_item(id) else {
            return false;
        };
        if self
            .item_definition(it.kind)
            .is_some_and(|def| def.flags.contains(flag))
        {
            return true;
        }
        if self.gun_slings_enabled() && self.map.catalog().gun_stats(it.kind).is_some() {
            let data = self.map.catalog();
            return self
                .gun_mods(id)
                .map(|(_, k)| k)
                .chain(data.integral_mods(it.kind))
                .any(|part| {
                    data.gun_stats(part).is_none()
                        && data
                            .definition_for_item(part)
                            .is_some_and(|def| def.flags.contains(flag))
                });
        }
        false
    }

    /// Whether this weapon also goes on the body: a gun with a strap, a lanyard
    /// or a clip on it, a bow, a rope.
    pub fn has_sling(&self, id: u64) -> bool {
        let own = |it: ItemInstance| {
            self.weapon_stats(it.kind).is_some() && self.has_worn_supply_armor(it.kind)
        };
        self.stored_item(id).is_some_and(own) || self.strapped(id)
    }

    /// Whether BN reads the `armor_data` of this type and this game does too.
    fn has_worn_supply_armor(&self, kind: Item) -> bool {
        self.item_definition(kind).is_some_and(|d| d.worn_supply)
            && self.armor_stats(kind).is_some()
    }

    /// Whether only a part of this gun lets it hang on the body. BN
    /// `find_armor_data` asks the type first.
    fn strapped(&self, id: u64) -> bool {
        let data = self.map.catalog();
        let gun = |it: &ItemInstance| data.gun_stats(it.kind).is_some();
        let Some(it) = self
            .stored_item(id)
            .filter(|it| self.gun_slings_enabled() && gun(it))
            .filter(|it| !self.has_worn_supply_armor(it.kind))
        else {
            return false;
        };
        self.gun_mods(id)
            .map(|(_, kind)| kind)
            .chain(data.integral_mods(it.kind))
            .any(|part| data.gun_mod_stats(part).is_some_and(|part| part.armor))
    }

    /// Dynamic armor values of a firearm made wearable by an `IS_ARMOR` gunmod
    /// (BN `item::is_armor`, `get_covered_body_parts`, `get_encumber`,
    /// `get_avg_coverage`, `get_layer`).
    pub(in crate::world) fn sling_armor(&self, id: u64) -> Option<(ArmorStats, ArmorProfile)> {
        if !self.strapped(id) {
            return None;
        }
        let it = self.stored_item(id)?;
        let volume_ml = if self.instance(id).is_some() {
            self.dimensions(it).1
        } else {
            self.cargo_dimensions(id)
                .map_or_else(|| self.dimensions(it).1, |(_, v)| v)
        };
        let layer = ArmorLayer::from_flags(|flag| self.instance_has_flag(id, flag));
        let max_damage = self
            .item_definition(it.kind)
            .and_then(|d| d.gun_durability.map(|g| g.max_damage))
            .unwrap_or(0);
        Some((
            ArmorStats::slung_gun(volume_ml),
            ArmorProfile::slung_gun(layer, max_damage),
        ))
    }

    /// Instance-aware armor profile: resolves `IS_ARMOR` gunmods on a specific
    /// physical firearm as well as type-level clothing profiles.
    pub fn armor_instance_profile(&self, id: u64) -> Option<ArmorProfile> {
        if let Some((_, profile)) = self.sling_armor(id) {
            return Some(profile);
        }
        self.armor_profile(self.stored_item(id)?.kind)
    }

    /// Return each worn item once, even if it covers more than one part.
    pub fn worn_armor_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.items.worn.armor()
    }

    pub fn armor_profile(&self, item: Item) -> Option<ArmorProfile> {
        if let Some((_, profile)) = self.powered_armor(item) {
            return Some(profile);
        }
        if self.shield_gear {
            if let Some(shield) = self.map.catalog().blocking_armor(item) {
                return Some(shield.1);
            }
        }
        if self.radiation_gear {
            if let Some(suit) = self.map.catalog().radiation_suit(item) {
                return Some(suit.1);
            }
        }
        if self.thermoregulation_enabled() && self.combat_enabled() {
            if let Some((_, profile)) = self.map.catalog().extremity_gear(item).or_else(|| {
                self.in_wave(gates::ITEMS_POWER_ARMOR)
                    .then(|| self.map.catalog().compatible_extremity_gear(item))
                    .flatten()
            }) {
                return Some(profile);
            }
        }
        if self.environment.is_some() {
            if let Some((_, mask, _)) = self.respirator(item) {
                return Some(mask);
            }
        }
        if self.keen_senses() {
            if let Some((_, profile)) = self.map.catalog().sense_gear(item) {
                return Some(profile);
            }
        }
        self.map
            .catalog()
            .armor_profile(item)
            .or_else(|| self.split_armor(item).map(|split| split.profile))
            .or_else(|| self.plain_armor(item).map(|plain| plain.1))
    }

    /// A garment that only the general rule of BN can wear.
    pub(super) fn plain_armor(&self, item: Item) -> Option<(ArmorStats, ArmorProfile)> {
        if !self.in_wave(gates::ITEMS_HOLSTERS)
            || !self.combat_enabled()
            || self.gear_flag(item, ARMOR_PLATE) && !self.in_wave(gates::ITEMS_ARMOR_PLATES)
            || self.never_worn(item)
        {
            return None;
        }
        self.map.catalog().plain_gear(item)
    }

    /// Whether the general rule is the one that wears `item`. BN lets such a
    /// garment go over or under anything.
    pub(in crate::world) fn worn_plainly(&self, item: Item) -> bool {
        self.plain_armor(item)
            .is_some_and(|(plain, _)| self.armor_stats(item) == Some(plain))
    }

    /// Armor with different values per body part. This does not ask for
    /// combat: imports place damaged copies before they enable it.
    pub fn split_armor(&self, item: Item) -> Option<SplitArmor> {
        if !self.in_wave(gates::ITEMS_SPLIT_ARMOR) {
            return None;
        }
        self.map.catalog().split_armor(item)
    }

    /// Character::run_cost adds the burden of feet and legs to a step. Only
    /// split garments count so far. `items-encumbrance-effects` replaces
    /// this sum with the one of all garments and must not add a second one.
    pub(in crate::world) fn split_stride(&self) -> f32 {
        let (feet, legs) = self
            .items
            .worn
            .clothing()
            .filter_map(|id| self.armor_instance_stats(id))
            .filter(|armor| armor.is_split())
            .fold((0, 0), |(feet, legs), a| {
                (
                    feet + a.encumbrance_foot(Side::Left) + a.encumbrance_foot(Side::Right),
                    legs + a.encumbrance_on(BodyPart::LegL) + a.encumbrance_on(BodyPart::LegR),
                )
            });
        let implants =
            |ids: [&str; 2]| -> u32 { ids.map(|id| self.implant_encumbrance(id)).iter().sum() };
        let feet = feet + implants(["foot_l", "foot_r"]);
        let legs = legs + implants(["leg_l", "leg_r"]);
        (feet as f32 * 2.5 + legs as f32 * 1.5) / 10.0
    }

    fn split_clothing(&self) -> impl Iterator<Item = ArmorStats> + '_ {
        self.items
            .worn
            .clothing()
            .filter_map(|id| self.armor_instance_stats(id))
            .filter(|armor| armor.is_split())
    }

    /// The old single-slot API presents the outermost layer on the torso.
    pub fn armor_instance(&self) -> Option<u64> {
        let mut clothing = self.items.worn.clothing();
        if !self.combat_enabled() {
            return clothing.next_back();
        }
        clothing
            .filter(|&id| {
                self.armor_instance_stats(id)
                    .is_some_and(|a| a.covers(BodyPart::Torso))
            })
            .max_by_key(|&id| self.armor_instance_profile(id).map(|p| p.layer))
    }

    pub fn armor_damage(&self, id: u64) -> Option<u32> {
        let (_, batch) = self.items.batch(id)?;
        self.armor_stats(batch.kind)
            .or_else(|| self.sling_armor(id).map(|(stats, _)| stats))?;
        Some(batch.damage)
    }

    /// BN `item::damage_level( 4 )` of anything that wears out, from an
    /// intact 0 to 4. A stack that counts by charges has none.
    pub fn wear_level(&self, id: u64) -> Option<u8> {
        if let Some(weapon) = self.weapon_condition(id) {
            return Some(crate::catalog::damage_level(
                weapon.damage,
                weapon.max_damage,
            ));
        }
        let damage = self.armor_damage(id)?;
        let profile = self.armor_profile(self.instance(id)?.kind)?;
        Some(profile.damage_level(damage))
    }

    pub(in crate::world) fn item_damage(&self, id: u64) -> u32 {
        self.items.batch(id).map_or(0, |(_, b)| b.damage)
    }

    pub(in crate::world) fn mouth_encumbrance(&self) -> u32 {
        self.worn_armor_ids()
            .filter_map(|id| {
                let kind = self.items.batches.get(&id)?.kind;
                let armor = self.armor_instance_stats(id)?;
                (armor.covers_mouth() || self.respirator(kind).is_some()).then(|| {
                    if armor.is_split() {
                        armor.encumbrance_mouth()
                    } else {
                        u32::from(armor.encumbrance)
                    }
                })
            })
            .sum()
    }

    pub(in crate::world) fn set_armor_damage(&mut self, id: u64, damage: u32) {
        debug_assert!(self.worn_armor_ids().any(|worn| worn == id));
        #[cfg(feature = "lua")]
        if let Some(item) = self.instance(id) {
            self.lua_durability(
                id,
                item.kind,
                self.armor_damage(id).unwrap_or_default(),
                damage,
            );
        }
        self.set_wear_units(id, damage);
    }

    /// The blow can break a storage garment even when its pockets are full.
    /// The carried contents remain available to move or drop after the hit.
    pub(in crate::world) fn destroy_armor(&mut self, id: u64) {
        debug_assert!(self.worn_armor_ids().any(|worn| worn == id));
        self.items.worn.remove(id);
        self.eject_tool_cell(id);
        self.spill_at_item(id);
        self.items.consume_one(id);
    }

    /// The burden of a part: worn items, and in a game with the natural
    /// body also mutations and athletics.
    pub fn clothing_encumbrance(&self, part: BodyPart) -> u32 {
        if self.natural_body() {
            self.site_encumbrance(part.into())
        } else {
            self.worn_burden(part)
        }
    }

    fn worn_burden(&self, part: BodyPart) -> u32 {
        self.items
            .worn
            .clothing()
            .filter_map(|id| self.armor_instance_stats(id))
            .map(|armor| armor.encumbrance_on(part))
            .sum::<u32>()
            + self
                .splints()
                .iter()
                .filter(|&&(_, limb)| limb == part)
                .filter_map(|&(id, _)| self.items.batch(id))
                .map(|(_, batch)| self.splint_encumbrance(batch.kind))
                .sum::<u32>()
            + self.implant_encumbrance(part.id())
    }

    /// Keep gloves in the clothing layers instead of the legacy single slot:
    /// since wave 3 for BN imports, and for all worlds from
    /// [`gates::ITEMS_LAYERED_GLOVES`].
    fn layered_gloves(&self) -> bool {
        self.layer_penalties_enabled()
            && (self.items.native_inventory || self.in_wave(gates::ITEMS_LAYERED_GLOVES))
    }

    /// The outermost pair, including a layer order chosen by the survivor.
    pub fn gloves_instance(&self) -> Option<u64> {
        if !self.layered_gloves() {
            return self.items.worn.gloves;
        }
        self.armor_order().into_iter().rfind(|id| {
            self.armor_stats(self.items.batches[id].kind)
                .is_some_and(ArmorStats::is_gloves)
        })
    }

    pub fn shield_instance(&self) -> Option<u64> {
        self.items.worn.shield_id()
    }

    pub fn shield_side(&self) -> Option<Side> {
        self.items.worn.shield.map(|(_, side)| side)
    }

    pub(in crate::world) fn shield_stats(&self) -> Option<ArmorStats> {
        self.armor_instance_stats(self.shield_instance()?)
    }

    fn glove_stats(&self) -> Option<ArmorStats> {
        self.armor_instance_stats(self.gloves_instance()?)
    }

    pub fn arm_encumbrance(&self, side: Side) -> u32 {
        let part = arm(side);
        if self.natural_body() {
            return self.site_encumbrance(part.into());
        }
        self.worn_burden(part)
            + self
                .shield_stats()
                .filter(|a| a.covers_on(part, self.shield_side()))
                .map_or(0, |a| u32::from(a.encumbrance))
    }

    pub fn hand_encumbrance(&self, side: Side) -> u32 {
        if self.natural_body() {
            return self.site_encumbrance(match side {
                Side::Left => BodySite::HandL,
                Side::Right => BodySite::HandR,
            });
        }
        [self.glove_stats(), self.shield_stats()]
            .into_iter()
            .flatten()
            .filter(|a| a.covers_hand(side, self.shield_side()))
            .map(|a| u32::from(a.encumbrance))
            .sum::<u32>()
            + self
                .split_clothing()
                .map(|a| a.encumbrance_hand(side))
                .sum::<u32>()
            + self.implant_encumbrance(match side {
                Side::Left => "hand_l",
                Side::Right => "hand_r",
            })
    }

    fn covers_site(
        &self,
        armor: &ArmorStats,
        kind: Item,
        side: Option<Side>,
        site: BodySite,
    ) -> bool {
        use BodySite as Site;
        match site {
            Site::Torso => armor.covers_on(BodyPart::Torso, side),
            Site::Head => armor.covers_on(BodyPart::Head, side),
            Site::Eyes => armor.covers_on(BodyPart::Eyes, side),
            Site::ArmL => armor.covers_on(BodyPart::ArmL, side),
            Site::ArmR => armor.covers_on(BodyPart::ArmR, side),
            Site::LegL => armor.covers_on(BodyPart::LegL, side),
            Site::LegR => armor.covers_on(BodyPart::LegR, side),
            Site::HandL => armor.covers_hand(Side::Left, side) || armor.suit_contact[0],
            Site::HandR => armor.covers_hand(Side::Right, side) || armor.suit_contact[0],
            Site::FootL => armor.covers_foot(Side::Left) || armor.suit_contact[1],
            Site::FootR => armor.covers_foot(Side::Right) || armor.suit_contact[1],
            Site::Mouth => armor.covers_mouth() || self.respirator(kind).is_some(),
        }
    }

    /// The burden of one worn copy on one of the twelve parts, or `None` if
    /// the copy does not cover it.
    pub fn site_cover(&self, id: u64, site: BodySite) -> Option<u32> {
        let kind = self.instance(id)?.kind;
        let base = self
            .armor_stats(kind)
            .or_else(|| self.sling_armor(id).map(|(stats, _)| stats))?;
        let side = self.shield_side();
        if !self.covers_site(&base, kind, side, site) {
            return None;
        }
        self.garment_cover(kind, self.armor_instance_stats(id)?, side, site)
    }

    /// A resident's garment is in cargo and has no player shield side.
    pub(in crate::world) fn stored_site_cover(
        &self,
        id: u64,
        site: BodySite,
        tiny: bool,
    ) -> Option<u32> {
        let kind = self.cargo_item(id)?.kind;
        let armor = self
            .sling_armor(id)
            .map(|(stats, _)| stats)
            .or_else(|| self.fitted_armor_stats(id, kind, tiny))?;
        self.garment_cover(kind, armor, None, site)
    }

    fn garment_cover(
        &self,
        kind: Item,
        armor: ArmorStats,
        side: Option<Side>,
        site: BodySite,
    ) -> Option<u32> {
        use BodySite as Site;
        let whole = u32::from(armor.encumbrance);
        let main = |part| {
            armor
                .covers_on(part, side)
                .then(|| armor.encumbrance_on(part))
        };
        let hand = |hand| {
            (armor.covers_hand(hand, side) || armor.suit_contact[0]).then(|| {
                if armor.is_split() {
                    armor.encumbrance_hand(hand)
                } else {
                    whole
                }
            })
        };
        let foot = |foot| {
            (armor.covers_foot(foot) || armor.suit_contact[1]).then(|| {
                if armor.is_split() {
                    armor.encumbrance_foot(foot)
                } else {
                    whole
                }
            })
        };
        match site {
            Site::Torso => main(BodyPart::Torso),
            Site::Head => main(BodyPart::Head),
            Site::Eyes => main(BodyPart::Eyes),
            Site::ArmL => main(BodyPart::ArmL),
            Site::ArmR => main(BodyPart::ArmR),
            Site::LegL => main(BodyPart::LegL),
            Site::LegR => main(BodyPart::LegR),
            Site::HandL => hand(Side::Left),
            Site::HandR => hand(Side::Right),
            Site::FootL => foot(Side::Left),
            Site::FootR => foot(Side::Right),
            Site::Mouth => (armor.covers_mouth() || self.respirator(kind).is_some()).then(|| {
                if armor.is_split() {
                    armor.encumbrance_mouth()
                } else {
                    whole
                }
            }),
        }
    }

    /// Whether some worn item has `flag` (BN `worn_with_flag`).
    pub(in crate::world) fn wears_flag(&self, flag: &str) -> bool {
        self.worn_armor_ids()
            .any(|id| self.instance_has_flag(id, flag))
    }

    /// Whether some worn item with `flag` covers the part.
    pub(in crate::world) fn wears_flag_on(&self, site: BodySite, flag: &str) -> bool {
        self.worn_armor_ids()
            .any(|id| self.instance_has_flag(id, flag) && self.site_cover(id, site).is_some())
    }

    /// Whether a worn item without `flag` covers the part
    /// (BN `exclusive_flag_coverage`). An altered copy is oversized by its
    /// present size.
    pub(in crate::world) fn flag_covers(&self, site: BodySite, flag: &str) -> bool {
        self.worn_armor_ids().any(|id| {
            if self.site_cover(id, site).is_none() {
                return false;
            }
            if flag == "OVERSIZE" && self.garment_sizing_enabled() {
                if self.sling_armor(id).is_some() {
                    return !self.instance_has_flag(id, flag);
                }
                return self.garment_adjustments(id).and_then(|a| a.size)
                    != Some(GarmentSize::Oversize);
            }
            !self.instance_has_flag(id, flag)
        })
    }

    /// The burden of one of the twelve parts in a game with the natural body:
    /// all worn copies that cover it, their layers, splints, implants,
    /// mutations and athletics, each once.
    pub fn site_encumbrance(&self, site: BodySite) -> u32 {
        let worn: u32 = self
            .worn_armor_ids()
            .filter_map(|id| self.site_cover(id, site))
            .sum();
        if !self.natural_body() {
            return worn;
        }
        let splint: u32 = self
            .splints()
            .iter()
            .filter(|&&(_, limb)| BodySite::from(limb) == site)
            .filter_map(|&(id, _)| self.items.batch(id))
            .map(|(_, batch)| self.splint_encumbrance(batch.kind))
            .sum();
        let implant = self.implant_encumbrance(site.id());
        // `calc_encumbrance` takes the present athletics skill from the total.
        let athletics = if self.training().is_some() {
            self.skill("swimming")
        } else {
            self.swimming_level()
        };
        (i64::from(worn)
            + i64::from(self.layer_penalty(site))
            + i64::from(splint)
            + i64::from(implant)
            + i64::from(self.mutation_burden(site))
            - i64::from(athletics))
        .clamp(0, i64::from(u32::MAX)) as u32
    }

    /// Dodge lost to the burden of the legs and the torso.
    pub(in crate::world) fn dodge_burden(&self) -> f32 {
        if !self.natural_body() {
            return 0.;
        }
        let burden = |site| self.site_encumbrance(site) as f32;
        (burden(BodySite::LegL) + burden(BodySite::LegR)) / 20. + burden(BodySite::Torso) / 10.
    }

    /// BN chooses the side with the lower existing burden on the parts
    /// the new item covers. Do not include a shield that is being replaced.
    fn preferred_side(&self, shield: ArmorStats) -> Side {
        let burden = |side| {
            let arm_cost = self.worn_burden(arm(side));
            let hand_cost: u32 = self
                .items
                .worn
                .clothing()
                .chain(self.items.worn.gloves)
                .filter(|_| shield.covers_hand(side, None))
                .filter_map(|id| self.armor_instance_stats(id))
                .map(|a| a.encumbrance_hand(side))
                .sum();
            arm_cost + hand_cost
        };
        if burden(Side::Left) <= burden(Side::Right) {
            Side::Left
        } else {
            Side::Right
        }
    }

    /// A shirt and trousers can share a layer. Replacing a full suit can
    /// displace both items, which must fit into the remaining pockets together.
    /// With [`Self::layer_penalties_enabled`] the survivor takes nothing off:
    /// BN refuses no layer, and a second garment there is only a burden.
    fn overlaps(&self, old_id: u64, new_id: Option<u64>, new: Item, stats: ArmorStats) -> bool {
        if self.layer_penalties_enabled()
            || self.sling_armor(old_id).is_some()
            || new_id.is_some_and(|id| self.sling_armor(id).is_some())
        {
            return false;
        }
        let old = self.items.batches[&old_id].kind;
        self.garments_clash(old, new, stats)
    }

    pub(in crate::world) fn garments_clash(&self, old: Item, new: Item, stats: ArmorStats) -> bool {
        let data = self.map.catalog();
        if self.filter_gear
            && data.gas_mask_filter(old).is_some()
            && data.gas_mask_filter(new).is_some()
        {
            // BN permits overlapping respirators, but a second rigid helmet
            // must still displace the first one.
            return data.filter_hood(old).is_some() && data.filter_hood(new).is_some();
        }
        // Power armor never takes the place of another garment. Its own
        // rules refuse a piece that does not fit.
        if self.powered_armor(old).is_some() || self.powered_armor(new).is_some() {
            return false;
        }
        // BN refuses no layer. These pieces never push another off.
        if self.worn_plainly(old) || self.worn_plainly(new) {
            return false;
        }
        if old == new {
            return true;
        }
        if self.expedition_badge(old)
            || self.expedition_badge(new)
            || self.mask_token(old)
            || self.mask_token(new)
        {
            return false;
        }
        if !self.combat_enabled() {
            return true;
        }
        let (Some(a), Some(b)) = (self.armor_profile(old), self.armor_profile(new)) else {
            return true;
        };
        if self.map.catalog().mask(old).is_some() && self.map.catalog().mask(new).is_some() {
            return true;
        }
        let previous = self.armor_stats(old).expect("worn garment");
        if stats.is_split() || previous.is_split() {
            return a.layer == b.layer
                && CoverPart::ALL.into_iter().any(|part| {
                    self.covers_part(new, stats, part) && self.covers_part(old, previous, part)
                });
        }
        a.layer == b.layer
            && (BodyPart::ALL
                .into_iter()
                .any(|p| stats.covers(p) && previous.covers(p))
                || [Side::Left, Side::Right]
                    .into_iter()
                    .any(|side| stats.covers_foot(side) && previous.covers_foot(side)))
    }

    /// Whether clothing covers one of BN's twelve parts, so that split
    /// garments also clash on hands and mouth.
    pub fn covers_part(&self, kind: Item, armor: ArmorStats, part: CoverPart) -> bool {
        match part {
            CoverPart::Body(part) => armor.covers(part),
            CoverPart::Mouth => armor.covers_mouth() || self.respirator(kind).is_some(),
            CoverPart::Hand(side) => armor.covers_hand(side, None) || armor.suit_contact[0],
            CoverPart::Foot(side) => armor.covers_foot(side) || armor.suit_contact[1],
        }
    }

    /// Character::can_wear permits at most MAX_WORN_PER_TYPE copies.
    pub(super) fn filter_limit_reached(&self, kind: Item) -> bool {
        if !self.filter_gear || self.map.catalog().gas_mask_filter(kind).is_none() {
            return false;
        }
        let only_one = self
            .item_definition(kind)
            .is_some_and(|d| d.flags.contains("ONLY_ONE"));
        self.worn_armor_ids()
            .filter(|id| self.items.batches[id].kind == kind)
            .nth(usize::from(!only_one))
            .is_some()
    }

    pub(super) fn free_armor_slot(&self, kind: Item, stats: ArmorStats) -> bool {
        self.free_armor_slot_inner(None, kind, stats)
    }

    pub(super) fn free_armor_slot_for(&self, id: u64, kind: Item, stats: ArmorStats) -> bool {
        self.free_armor_slot_inner(Some(id), kind, stats)
    }

    fn free_armor_slot_inner(&self, id: Option<u64>, kind: Item, stats: ArmorStats) -> bool {
        if self.mutation_blocks_gear(kind) || self.filter_limit_reached(kind) {
            return false;
        }
        let worn = &self.items.worn;
        if stats.is_shield() {
            worn.shield.is_none()
        } else if stats.is_gloves() && !self.layered_gloves() {
            worn.gloves.is_none()
        } else {
            !worn
                .clothing()
                .any(|old| self.overlaps(old, id, kind, stats))
        }
    }

    pub(in crate::world) fn wearing(&self, id: u64, stats: ArmorStats) -> Worn {
        let mut worn = self.items.worn.clone();
        if stats.is_shield() {
            if let Some(old) = worn.shield_id() {
                worn.remove(old);
            }
            worn.shield = Some((id, self.preferred_side(stats)));
            worn.layers.push(id);
        } else if stats.is_gloves() && !self.layered_gloves() {
            worn.gloves = Some(id);
        } else {
            let kind = self.items.batch(id).expect("selected garment").1.kind;
            let shield = worn.shield_id();
            worn.layers
                .retain(|&old| Some(old) == shield || !self.overlaps(old, Some(id), kind, stats));
            // BN inserts new armor after existing pieces on its layer. Retain
            // that tie in the saved worn ids without reordering other clothes.
            let over_shield = shield.is_some_and(|sid| {
                self.map
                    .catalog()
                    .blocking_armor(kind)
                    .is_some_and(|(_, guard)| {
                        self.armor_profile(self.items.batches[&sid].kind)
                            .is_some_and(|s| s.layer == guard.layer)
                    })
            });
            if over_shield {
                worn.layers.push(id);
            } else {
                worn.layers.insert(worn.shield_index(), id);
            }
        }
        worn
    }

    pub(in crate::world) fn set_shield_side(&mut self, id: u64, side: Side) -> Outcome {
        if let Some(at) = self.splints().iter().position(|&(splint, _)| splint == id) {
            return self.swap_splint(at, side);
        }
        if self.shield_instance() != Some(id) || self.shield_side() == Some(side) {
            return Outcome::Blocked;
        }
        self.items.worn.shield = Some((id, side));
        Outcome::ShieldSide(side)
    }

    /// BN `change_side`: a splint can also go to a healthy limb, but only to
    /// one without a splint.
    fn swap_splint(&mut self, at: usize, side: Side) -> Outcome {
        let limb = self.items.worn.splints[at].1;
        let leg = matches!(limb, BodyPart::LegL | BodyPart::LegR);
        let next = match (leg, side) {
            (false, Side::Left) => BodyPart::ArmL,
            (false, Side::Right) => BodyPart::ArmR,
            (true, Side::Left) => BodyPart::LegL,
            (true, Side::Right) => BodyPart::LegR,
        };
        if next == limb || self.splinted(next) {
            return Outcome::Blocked;
        }
        self.items.worn.splints[at].1 = next;
        Outcome::ShieldSide(side)
    }

    pub(in crate::world) fn hands_restricted(&self) -> bool {
        self.hinders_hands_without(None)
    }

    /// The same once `off` is no longer on the body.
    pub(super) fn hinders_hands_without(&self, off: Option<u64>) -> bool {
        self.worn_armor_ids()
            .filter(|&id| Some(id) != off)
            .any(|id| self.hinders_hands(id))
    }

    /// BN `flag_RESTRICT_HANDS`: a shield, a briefcase or a hide bag.
    pub(super) fn hinders_hands(&self, id: u64) -> bool {
        let Some(kind) = self.stored_item(id).map(|it| it.kind) else {
            return false;
        };
        self.is_shield(kind)
            || self.in_wave(gates::ITEMS_WORN_SUPPLIES) && self.gear_flag(kind, "RESTRICT_HANDS")
    }

    pub(super) fn is_shield(&self, kind: Item) -> bool {
        self.armor_stats(kind)
            .is_some_and(ArmorStats::restricts_hands)
    }

    /// BN's item::is_two_handed for a medium human. Include liquid and
    /// compare the same integer number of 113 gram units as the engine.
    pub(in crate::world) fn needs_two_hands(&self, it: ItemInstance, weight_mg: u64) -> bool {
        let strength = self.survivor().map_or(8, |s| s.strength);
        self.item_definition(it.kind)
            .is_some_and(|def| def.flags.contains("ALWAYS_TWOHAND"))
            || weight_mg / 113_000 > u64::from(strength) * 4
    }

    pub fn is_two_handed(&self, id: u64) -> bool {
        self.instance(id)
            .is_some_and(|it| self.needs_two_hands(it, self.dimensions(it).0))
    }

    pub(in crate::world) fn incompatible_gear(&self, it: ItemInstance) -> bool {
        if self.weapon_stats(it.kind).is_some()
            || self.armor_stats(it.kind).is_none() && self.any_grip(it.kind).is_some()
        {
            self.hands_restricted() && self.is_two_handed(it.id)
        } else {
            self.armor_stats(it.kind)
                .is_some_and(ArmorStats::restricts_hands)
                && self
                    .weapon_instance()
                    .is_some_and(|id| self.is_two_handed(id))
        }
    }

    /// Raw Character::item_handling_cost. Worn and wielded drops use their
    /// own removal costs. Apply the survivor's speed only to elapsed time.
    pub fn handling_cost(&self, id: u64) -> Option<u32> {
        Some(self.handling_moves(self.instance(id)?))
    }

    /// BN `avatar::wield`: what is worn is nearer than the bag.
    pub(in crate::world) fn wield_moves(&self, it: ItemInstance) -> u32 {
        let base = if it.equipped { 50 } else { 100 };
        self.gear_handling(it, base, true)
    }

    pub(in crate::world) fn handling_moves(&self, it: ItemInstance) -> u32 {
        let (weight, volume) = self.dimensions(it);
        self.handling_cost_for_size(it, weight, volume)
    }

    /// Use the dimensions of the selected charges, rounded once for the pack.
    pub(in crate::world) fn handling_cost_for_size(
        &self,
        it: ItemInstance,
        weight: u64,
        volume: u64,
    ) -> u32 {
        let left = self.hand_encumbrance(Side::Left);
        let right = self.hand_encumbrance(Side::Right);
        let penalty = if self.needs_two_hands(it, weight) {
            left + right
        } else {
            left.min(right)
        };
        (100 + (volume / 20).min(200) as u32 + penalty).min(400)
    }
}
