//! The passive numbers of carried relics: BN's recalculate_enchantment_cache
//! sums every active enchantment, then each rule asks for its own value.

mod grants;

use std::collections::BTreeSet;

use super::{gates, World};
use crate::{
    catalog::enchantments::{damage_suffix, Condition, Passive, Values},
    DamageType, DamageUnit,
};

/// One added and multiplied pair of a melee roll.
#[derive(Clone, Copy, Debug, Default)]
struct Bonus {
    add: f64,
    multiply: f64,
}

impl Bonus {
    fn of(values: &Values, id: &str) -> Self {
        let add = values.bonus(id, 0.);
        Self {
            add,
            multiply: values.bonus(id, 1.) - add,
        }
    }

    /// BN truncates the bonus, not the sum.
    fn apply(self, base: f64) -> f64 {
        (base + (self.add + base * self.multiply).trunc()).max(0.)
    }
}

/// What relics add to a swing. The default changes nothing.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::world) struct MeleeRelic {
    /// MELEE_DAMAGE of the character for bash, cut and stab, and of the
    /// weapon alone for every other kind, as in src/melee.cpp.
    damage: [Bonus; DamageType::ALL.len()],
    item_penetration: [Bonus; DamageType::ALL.len()],
    melee_penetration: [Bonus; DamageType::ALL.len()],
}

fn slot(kind: DamageType) -> usize {
    DamageType::ALL
        .iter()
        .position(|&other| other == kind)
        .expect("listed damage kind")
}

impl MeleeRelic {
    pub(in crate::world) fn damage(&self, kind: DamageType, amount: f32) -> f32 {
        self.damage[slot(kind)].apply(f64::from(amount)) as f32
    }

    /// Whether the kind can gain damage from nothing.
    pub(in crate::world) fn adds(&self, kind: DamageType) -> bool {
        self.damage[slot(kind)].add >= 1.
    }

    /// item::bonus_from_enchantments of the weapon, in BN's two steps.
    pub(in crate::world) fn penetration(&self, kind: DamageType, base: u32) -> u32 {
        let at = slot(kind);
        let first = self.item_penetration[at].apply(f64::from(base));
        self.melee_penetration[at].apply(first) as u32
    }
}

impl World<'_> {
    fn relics_count(&self) -> bool {
        self.map.catalog().has_relics() && self.in_wave(gates::ITEMS_RELIC_PASSIVE_SUMS)
    }

    /// enchantment::is_active for a carried item.
    fn relic_applies(&self, id: u64, passive: &Passive) -> bool {
        passive.conditions.iter().all(|condition| match condition {
            Condition::Active => passive.powered,
            Condition::Inactive => !passive.powered,
            Condition::Held => true,
            Condition::Wield => self.weapon_instance() == Some(id),
            Condition::Worn => self.worn_armor_ids().any(|worn| worn == id),
            Condition::Underground => self.elevation() < 0,
            Condition::Aboveground => self.elevation() >= 0,
            Condition::Never => false,
        })
    }

    /// The active effects of one carried item.
    fn item_passives(&self, id: u64) -> impl Iterator<Item = &Passive> + '_ {
        self.instance(id)
            .filter(|item| item.position.is_none() && self.relics_count())
            .map_or(&[][..], |item| self.map.catalog().relic_passives(item.kind))
            .iter()
            .filter(move |passive| self.relic_applies(id, passive))
    }

    /// The sum over everything carried, worn and wielded. Copies stack.
    fn relic_values(&self) -> Values {
        let mut sum = Values::default();
        if !self.relics_count() {
            return sum;
        }
        let data = self.map.catalog();
        // Look at whole stacks first. Stats are asked for often.
        let carried = self.items.batches().filter(|(_, batch)| {
            batch.position.is_none() && !data.relic_passives(batch.kind).is_empty()
        });
        let ids = carried
            .flat_map(|(first, batch)| (0..batch.units()).map(move |n| first + u64::from(n)));
        for id in ids {
            for passive in self.item_passives(id) {
                sum.merge(&passive.values);
            }
        }
        sum
    }

    /// Character::reset_stats: a truncated bonus on the base ability.
    pub(in crate::world) fn relic_stat(&self, id: &str, base: u8) -> i32 {
        self.relic_values().bonus(id, f64::from(base)).trunc() as i32
    }

    /// Character::recalc_speed_bonus: the bonus comes from the speed after the
    /// mutation factor and is added before that factor applies.
    pub(in crate::world) fn relic_speed(&self, speed: u32, factor: f32, floor: u32) -> u32 {
        let values = self.relic_values();
        if values.is_empty() {
            return speed;
        }
        let shown = ((speed as f32 * factor).round() as u32).max(floor);
        let bonus = values.bonus("SPEED", f64::from(shown)).trunc() as i64;
        (i64::from(speed) + bonus).clamp(0, i64::from(u32::MAX)) as u32
    }

    /// armor_enchantment_adjust: it changes the damage before the armor.
    pub(in crate::world) fn relic_protect(&self, unit: &mut DamageUnit) {
        let id = format!("ARMOR_{}", damage_suffix(unit.kind));
        let amount = f64::from(unit.amount);
        let changed = amount + self.relic_values().bonus(&id, amount);
        unit.amount = changed.clamp(0., f64::from(u16::MAX)) as u16;
    }

    /// item_armor_enchantment_adjust of one worn layer.
    pub(in crate::world) fn relic_item_armor(&self, armor: u64, unit: &mut DamageUnit) {
        let id = format!("ITEM_ARMOR_{}", damage_suffix(unit.kind));
        let amount = f64::from(unit.amount);
        let bonus: f64 = self
            .item_passives(armor)
            .map(|passive| passive.values.bonus(&id, amount))
            .sum();
        unit.amount = (amount + bonus).clamp(0., f64::from(u16::MAX)) as u16;
    }

    /// The bonuses of a swing with `weapon`, or with bare hands.
    pub(in crate::world) fn relic_melee(&self, weapon: Option<u64>) -> MeleeRelic {
        let mut melee = MeleeRelic::default();
        if !self.relics_count() {
            return melee;
        }
        let all = self.relic_values();
        let mut own = Values::default();
        for passive in weapon.into_iter().flat_map(|id| self.item_passives(id)) {
            own.merge(&passive.values);
        }
        if all.is_empty() && own.is_empty() {
            return melee;
        }
        for (at, &kind) in DamageType::ALL.iter().enumerate() {
            let name = damage_suffix(kind);
            let source = match kind {
                DamageType::Bash | DamageType::Cut | DamageType::Stab => &all,
                _ => &own,
            };
            melee.damage[at] = Bonus::of(source, &format!("MELEE_DAMAGE_{name}"));
            melee.item_penetration[at] = Bonus::of(&own, &format!("ITEM_ARMOR_PENETRATION_{name}"));
            melee.melee_penetration[at] =
                Bonus::of(&own, &format!("MELEE_ARMOR_PENETRATION_{name}"));
        }
        melee
    }

    /// The parts of this item's passive effects that have no rule yet, for the
    /// item information. Empty in a game without the relic rules.
    pub fn unsupported_relic_values(&self, id: u64) -> Vec<&str> {
        if !self.relics_count() {
            return Vec::new();
        }
        let Some(item) = self.instance(id).or_else(|| self.cargo_item(id)) else {
            return Vec::new();
        };
        let passives = self.map.catalog().relic_passives(item.kind);
        let names: BTreeSet<&str> = passives
            .iter()
            .flat_map(|passive| &passive.unsupported)
            .map(String::as_str)
            .collect();
        names.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::{Catalog, MapSpec, Point, Survivor, Wave, World};
    use serde_json::json;

    /// Checks: relic values reach the abilities that spells, dodging and
    /// skills read, only in a game with the rule. Why: these abilities have
    /// no public value. How: carry a charm with a value for each of them.
    #[test]
    fn carried_values_change_each_ability() {
        let records = json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
            {"type":"GENERIC","id":"charm","relic_data":{"passive_effects":[{"values":[
                {"value":"STRENGTH","add":2},{"value":"DEXTERITY","multiply":0.5},
                {"value":"INTELLIGENCE","add":-3},{"value":"PERCEPTION","add":40}]}]}}
        ]);
        let data = Catalog::from_json(&records.to_string()).unwrap();
        for (wave, expected) in [(Some(Wave::CURRENT), [10, 12, 5, 48]), (None, [8; 4])] {
            let map: MapSpec =
                serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
            let mut w = World::new(map.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            if let Some(wave) = wave {
                w.enable_wave(wave).unwrap();
            }
            let charm = data.item_kind("charm").unwrap();
            w.place_item(Point { x: 1, y: 0 }, charm, 1).unwrap();
            assert_eq!(w.spell_survivor().unwrap().strength, 8, "not carried yet");
            w.apply(crate::Action::Step(crate::Direction::East));
            let s = w.spell_survivor().unwrap();
            let found = [
                s.strength,
                s.dexterity,
                w.effective_intelligence(8),
                w.perception(),
            ];
            assert_eq!(found, expected);
        }
    }

    /// Checks: every BN item with `passive_effects` has them after loading,
    /// and its powered form alone counts as ACTIVE. Why: inheritance or a
    /// second definition could drop them. How: the ids of data/json.
    #[test]
    fn every_bn_relic_item_is_read() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load_for_mission(&root).unwrap();
        let passives = |id: &str| {
            let kind = data.item_kind(id).unwrap_or_else(|| panic!("{id}"));
            data.relic_passives(kind)
        };
        for id in "DEBUG_hammer architect_cube chaos_dagger chaos_dagger_on \
            clairvoyance_plus_plus_rod control_laptop control_laptop_music \
            control_laptop_screen_lit debug_active_relic_test debug_pacifist_enchantment \
            debug_pain_enchantment debug_trait_enchantment exosuit_industrial \
            exosuit_military exosuit_survivor goggles_ir knife_stinger knife_triffid \
            onyx_eye phase_immersion_suit power_armor_basic power_armor_exo_1 \
            power_armor_exo_2 power_armor_exo_3 power_armor_heavy \
            power_armor_helmet_basic power_armor_helmet_heavy power_armor_helmet_light \
            power_armor_light radiation_triangle rm13_armor spear_stinger spear_triffid \
            test_enchanted_hawkeye thermal_cooling thermal_cooling_mask \
            thermal_cooling_suit tinfoil_hat wrist_comp_control"
            .split_whitespace()
        {
            assert!(!passives(id).is_empty(), "{id}");
        }
        for id in ["exosuit_military", "power_armor_exo_1", "rm13_armor"] {
            assert!(!passives(id)[0].powered, "{id}");
            assert!(passives(&format!("{id}_on"))[0].powered, "{id}_on");
        }
    }
}
