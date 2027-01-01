//! The passive numbers of relics and implants: BN's recalculate_enchantment_cache
//! sums every active enchantment, then each rule asks for its own value.

mod grants;
mod hit_effects;
mod intermittent;

use std::collections::BTreeSet;

use super::{gates, World};
use crate::{
    catalog::enchantments::{damage_suffix, Condition, Passive, Values},
    fingerprint::Fingerprint,
    DamageType, DamageUnit, Item,
};

/// Bounds far outside any BN number, which keep later sums from overflowing.
const STAT_LIMIT: f64 = 10_000.;
const SPEED_LIMIT: f64 = 1_000_000.;

/// One added and multiplied pair of a melee roll.
#[derive(Clone, Copy, Debug, Default)]
struct Term {
    add: f64,
    multiply: f64,
}

impl Term {
    fn of(values: &Values, id: &str) -> Self {
        let (add, multiply) = values.pair(id);
        Self {
            add: add as f64,
            multiply,
        }
    }
}

/// The terms of one roll. BN sums the character's cache into one term. A weapon
/// alone can have two active enchantments, the one without conditions and the
/// one for its on or off state, and BN truncates each of them.
#[derive(Clone, Copy, Debug, Default)]
struct Bonus([Term; 2]);

impl Bonus {
    /// BN truncates the bonus, not the sum.
    fn apply(self, base: f64) -> f64 {
        base + self
            .0
            .iter()
            .map(|term| (term.add + base * term.multiply).trunc())
            .sum::<f64>()
    }

    /// item::bonus_from_enchantments without a character: an enchantment counts
    /// only with the exact value, not with the value of its family alone.
    fn of_weapon(passives: &[&Passive], id: &str) -> Self {
        let mut terms = [Term::default(); 2];
        let having = passives.iter().filter(|p| p.values.has(id));
        for (term, passive) in terms.iter_mut().zip(having) {
            *term = Term::of(&passive.values, id);
        }
        Self(terms)
    }

    fn is_zero(self) -> bool {
        self.0.iter().all(|t| t.add == 0. && t.multiply == 0.)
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
    /// `ENCH_CVD_MACHINE`: ten and 35% more armor penetration for cuts and
    /// stabs. The 30% more damage is added to the weapon itself.
    pub(in crate::world) fn coat_with_diamond(&mut self) {
        for kind in [DamageType::Cut, DamageType::Stab] {
            let terms = &mut self.item_penetration[slot(kind)].0;
            let free = usize::from(!(terms[0].add == 0. && terms[0].multiply == 0.));
            terms[free].add += 10.;
            terms[free].multiply += 0.35;
        }
    }

    pub(in crate::world) fn damage(&self, kind: DamageType, amount: f32) -> f32 {
        self.damage[slot(kind)].apply(f64::from(amount)).max(0.) as f32
    }

    /// Whether the kind can gain damage from nothing.
    pub(in crate::world) fn adds(&self, kind: DamageType) -> bool {
        self.damage[slot(kind)].apply(0.) >= 1.
    }

    /// The penetration of one unit of a swing from that of the attack and of
    /// the buffs, or None if the weapon has no value for the kind. BN adds the
    /// buffs after the weapon's two steps for bash and cut, and before them for
    /// every other kind.
    pub(in crate::world) fn penetration(
        &self,
        kind: DamageType,
        attack: u32,
        buffs: i32,
    ) -> Option<u32> {
        let at = slot(kind);
        let (item, melee) = (self.item_penetration[at], self.melee_penetration[at]);
        if item.is_zero() && melee.is_zero() {
            return None;
        }
        let (early, late) = match kind {
            DamageType::Bash | DamageType::Cut => (0, buffs),
            _ => (buffs, 0),
        };
        let base = f64::from(attack) + f64::from(early);
        let total = melee.apply(item.apply(base)) + f64::from(late);
        Some(total.max(0.) as u32)
    }

    /// A relic that only multiplies the penetration of one kind.
    #[cfg(test)]
    pub(in crate::world) fn multiplying_penetration(kind: DamageType, multiply: f64) -> Self {
        let mut relic = Self::default();
        relic.melee_penetration[slot(kind)].0[0].multiply = multiply;
        relic
    }
}

/// Add a relic's bonus to the damage, which stays at zero or more, and
/// return how much it rose.
fn change(unit: &mut DamageUnit, bonus: f64) -> u16 {
    let before = unit.amount;
    unit.amount = (f64::from(before) + bonus).clamp(0., f64::from(u16::MAX)) as u16;
    unit.amount.saturating_sub(before)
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
    pub(in crate::world) fn item_passives(&self, id: u64) -> impl Iterator<Item = &Passive> + '_ {
        self.instance(id)
            .filter(|item| item.position.is_none() && self.relics_count())
            .map_or(&[][..], |item| self.map.catalog().relic_passives(item.kind))
            .iter()
            .filter(move |passive| self.relic_applies(id, passive))
    }

    /// Visit carried outer instances of items having any passive matching
    /// `keep`, stopping early once `visit` returns `true`.
    fn visit_carried_relics(
        &self,
        keep: impl Fn(&Passive) -> bool,
        mut visit: impl FnMut(u64) -> bool,
    ) -> bool {
        let data = self.map.catalog();
        let relics = |kind| data.relic_passives(kind).iter().any(&keep);
        for (first, batch) in self.items.carried_of(relics) {
            for n in 0..batch.units() {
                if visit(first + u64::from(n)) {
                    return true;
                }
            }
        }
        false
    }

    /// Whether a carried device with an active effect shows warmth.
    pub(super) fn relic_infrared(&self) -> bool {
        if !self.relics_count() {
            return false;
        }
        self.visit_carried_relics(
            |p| p.infrared,
            |id| self.item_passives(id).any(|p| p.infrared),
        )
    }

    fn relic_counts_or_bionics(&self) -> bool {
        self.relics_count()
            || self.bionic_enchantments_enabled()
            || self.effect_enchantments_enabled()
    }

    pub(in crate::world) fn bionic_enchantments_enabled(&self) -> bool {
        self.in_wave(gates::BIONIC_ENCHANTMENTS) && self.map.catalog().has_bionic_enchantments()
    }

    pub(in crate::world) fn effect_enchantments_enabled(&self) -> bool {
        self.in_wave(gates::EFFECT_BASE_ENCHANTMENTS)
            && self.map.catalog().has_effect_enchantments()
    }

    /// enchantment::is_active for an active status effect `base_enchantments` entry.
    fn effect_applies(&self, passive: &Passive) -> bool {
        passive.conditions.iter().all(|condition| match condition {
            Condition::Underground => self.elevation() < 0,
            Condition::Aboveground => self.elevation() >= 0,
            Condition::Active
            | Condition::Inactive
            | Condition::Held
            | Condition::Wield
            | Condition::Worn
            | Condition::Never => false,
        })
    }

    /// Visit passives from `base_enchantments` on currently active status effects (`#397`),
    /// covering `native_modifiers()`, spell-granted `spell_effects()`, and relic/bionic
    /// `ench_effects` (`#439`, gated on `gates::RELIC_ENCH_EFFECTS`).
    fn visit_active_effect_passives(
        &self,
        keep: impl Fn(&Passive) -> bool,
        mut visit: impl FnMut(&Passive) -> bool,
    ) -> bool {
        if !self.effect_enchantments_enabled() {
            return false;
        }
        let data = self.map.catalog();
        for active in self.native_modifiers() {
            for passive in data.effect_passives(active.id) {
                if keep(passive) && self.effect_applies(passive) && visit(passive) {
                    return true;
                }
            }
        }
        for eff in self.spell_effects() {
            let Some(id) = data
                .effect_rules(&eff.spell)
                .and_then(|r| r.status.as_deref())
            else {
                continue;
            };
            for passive in data.effect_passives(id) {
                if keep(passive) && self.effect_applies(passive) && visit(passive) {
                    return true;
                }
            }
        }
        if self.in_wave(gates::RELIC_ENCH_EFFECTS) {
            for id in self.relic_granted_effects().into_keys() {
                for passive in data.effect_passives(&id) {
                    if keep(passive) && self.effect_applies(passive) && visit(passive) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// enchantment::is_active for an installed bionic.
    fn bionic_applies(&self, id: &str, passive: &Passive) -> bool {
        passive.conditions.iter().all(|condition| match condition {
            Condition::Active => self.bionic_active(id),
            Condition::Inactive => !self.bionic_active(id),
            Condition::Underground => self.elevation() < 0,
            Condition::Aboveground => self.elevation() >= 0,
            Condition::Held | Condition::Wield | Condition::Worn | Condition::Never => false,
        })
    }

    /// Visit active passives of installed bionics matching `keep`, skipping
    /// `bio_carbon` because `relic_protect` already applies it directly.
    fn visit_installed_bionic_passives(
        &self,
        keep: impl Fn(&Passive) -> bool,
        mut visit: impl FnMut(&str, &Passive) -> bool,
    ) -> bool {
        if !self.bionic_enchantments_enabled() {
            return false;
        }
        let data = self.map.catalog();
        for (bionic, _) in self.installed_bionics() {
            if bionic.id == "bio_carbon" {
                continue;
            }
            for passive in data.bionic_passives(&bionic.id) {
                if keep(passive)
                    && self.bionic_applies(&bionic.id, passive)
                    && visit(&bionic.id, passive)
                {
                    return true;
                }
            }
        }
        false
    }

    /// The sum over everything carried, worn, wielded, and installed bionics. Copies stack.
    fn relic_values(&self) -> Values {
        let mut sum = Values::default();
        if !self.relic_counts_or_bionics() {
            return sum;
        }
        if self.relics_count() {
            self.visit_carried_relics(
                |_| true,
                |id| {
                    for passive in self.item_passives(id) {
                        sum.merge(&passive.values);
                    }
                    false
                },
            );
        }
        self.visit_installed_bionic_passives(
            |p| !p.values.is_empty(),
            |_, passive| {
                sum.merge(&passive.values);
                false
            },
        );
        self.visit_active_effect_passives(
            |p| !p.values.is_empty(),
            |passive| {
                sum.merge(&passive.values);
                false
            },
        );
        sum
    }

    /// `MANA_CAP` and `MANA_REGEN` summed across active carried relics and installed bionics.
    fn relic_mana_values(&self) -> Values {
        let mut sum = Values::default();
        if !self.in_wave(gates::MAGIC_MANA_BONUSES) {
            return sum;
        }
        if self.relics_count() {
            self.visit_carried_relics(
                |_| true,
                |id| {
                    for passive in self.item_passives(id) {
                        sum.merge(&passive.mana);
                    }
                    false
                },
            );
        }
        self.visit_installed_bionic_passives(
            |p| !p.mana.is_empty(),
            |_, passive| {
                sum.merge(&passive.mana);
                false
            },
        );
        self.visit_active_effect_passives(
            |p| !p.mana.is_empty(),
            |passive| {
                sum.merge(&passive.mana);
                false
            },
        );
        sum
    }

    pub(in crate::world) fn relic_mana_cap(&self, natural_cap: f64) -> f64 {
        self.relic_mana_values()
            .bonus("MANA_CAP", natural_cap)
            .trunc()
    }

    pub(in crate::world) fn relic_mana_regen(&self, natural_regen: f64) -> f64 {
        self.relic_mana_values().bonus("MANA_REGEN", natural_regen)
    }

    /// Extra values (`BONUS_DODGE`, `CLIMATE_CONTROL*`) summed across active
    /// carried relics and installed bionics.
    fn relic_bonus_values(&self) -> Values {
        let mut sum = Values::default();
        if self.relics_count() {
            self.visit_carried_relics(
                |_| true,
                |id| {
                    for passive in self.item_passives(id) {
                        sum.merge(&passive.bonus);
                    }
                    false
                },
            );
        }
        self.visit_installed_bionic_passives(
            |p| !p.bonus.is_empty(),
            |_, passive| {
                sum.merge(&passive.bonus);
                false
            },
        );
        self.visit_active_effect_passives(
            |p| !p.bonus.is_empty(),
            |passive| {
                sum.merge(&passive.bonus);
                false
            },
        );
        sum
    }

    /// BN `BONUS_DODGE` (`src/character_turn.cpp:910`) added to dodge attempts.
    pub(in crate::world) fn relic_bonus_dodges(&self) -> i32 {
        if !self.in_wave(gates::ENCHANTMENT_BONUS_DODGE) || !self.relic_counts_or_bionics() {
            return 0;
        }
        self.relic_bonus_values()
            .bonus("BONUS_DODGE", 1.0)
            .trunc()
            .clamp(-1000., 1000.) as i32
    }

    /// Active `CLIMATE_CONTROL*` values for `thermal.rs` (`src/character.cpp:11468-11493`).
    pub(in crate::world) fn relic_climate_control(&self) -> Option<ClimateControl> {
        if !self.in_wave(gates::ENCHANTMENT_CLIMATE_CONTROL) || !self.relic_counts_or_bionics() {
            return None;
        }
        let values = self.relic_bonus_values();
        (!values.is_empty()).then_some(ClimateControl(values))
    }

    /// BN `MOVE_COST` (`src/character.cpp:12196-12201`) applied to movement points.
    pub(in crate::world) fn relic_move_cost(&self, base: u32) -> u32 {
        if !self.in_wave(gates::ENCHANTMENT_MOVE_COST) || !self.relic_counts_or_bionics() {
            return base;
        }
        let values = self.relic_bonus_values();
        if !values.has("MOVE_COST") {
            return base;
        }
        let min_cost = self.map.catalog().stamina_rules().min_move_cost.max(1);
        let delta = values.bonus("MOVE_COST", base as f64);
        (base as f64 + delta).max(f64::from(min_cost)) as u32
    }

    /// BN `CLAIRVOYANCE` range (`src/character.cpp:1038-1042`) across active
    /// carried relics, installed bionics, and active effect `base_enchantments`.
    pub(in crate::world) fn relic_clairvoyance(&self) -> u16 {
        if !self.in_wave(gates::ENCHANTMENT_CLAIRVOYANCE) || !self.relic_counts_or_bionics() {
            return 0;
        }
        let mut best = 0_i32;
        if self.relics_count() {
            self.visit_carried_relics(
                |p| p.clairvoyance > 0,
                |id| {
                    for passive in self.item_passives(id) {
                        best = best.max(passive.clairvoyance);
                    }
                    false
                },
            );
        }
        self.visit_installed_bionic_passives(
            |p| p.clairvoyance > 0,
            |_, passive| {
                best = best.max(passive.clairvoyance);
                false
            },
        );
        self.visit_active_effect_passives(
            |p| p.clairvoyance > 0,
            |passive| {
                best = best.max(passive.clairvoyance);
                false
            },
        );
        best.clamp(0, i32::from(u16::MAX)) as u16
    }
}

/// Active `CLIMATE_CONTROL*` enchantment totals sampled once per thermal tick.
pub(in crate::world) struct ClimateControl(Values);

impl ClimateControl {
    /// Adjust `target_centi_c` toward `3700` (BN `BODYTEMP_NORM`, 5 legacy units = 1 centi_c).
    pub(in crate::world) fn adjust(
        &self,
        part: crate::world::environment::ThermalPart,
        target: i32,
    ) -> i32 {
        use crate::world::environment::ThermalPart::*;
        if target == 3700 {
            return target;
        }
        let prefix = if target > 3700 {
            "CLIMATE_CONTROL_COOLING"
        } else {
            "CLIMATE_CONTROL_HEATING"
        };
        let (group, exact) = match part {
            Torso => (None, "TORSO"),
            Head => (None, "HEAD"),
            Mouth => (None, "MOUTH"),
            ArmL => (Some("ARM"), "ARM_L"),
            ArmR => (Some("ARM"), "ARM_R"),
            HandL => (Some("HAND"), "HAND_L"),
            HandR => (Some("HAND"), "HAND_R"),
            LegL => (Some("LEG"), "LEG_L"),
            LegR => (Some("LEG"), "LEG_R"),
            FootL => (Some("FOOT"), "FOOT_L"),
            FootR => (Some("FOOT"), "FOOT_R"),
        };
        let mut add = 0_i64;
        let mut mul = 0_f64;
        let mut fold = |id: &str| {
            let (a, m) = self.0.pair(id);
            add = add.saturating_add(a);
            mul += m;
        };
        fold("CLIMATE_CONTROL");
        fold(prefix);
        fold(&format!("CLIMATE_CONTROL_{exact}"));
        fold(&format!("{prefix}_{exact}"));
        if let Some(g) = group {
            fold(&format!("CLIMATE_CONTROL_{g}"));
            fold(&format!("{prefix}_{g}"));
        }
        let base_legacy = (target - 3700) * 5 + 5000;
        let delta = ((add as f64 + f64::from(base_legacy) * mul).trunc() as i32) / 5;
        if target > 3700 {
            (target - delta).max(3700)
        } else {
            (target + delta).min(3700)
        }
    }
}

impl World<'_> {
    /// Character::reset_stats: a truncated bonus on the base ability.
    pub(in crate::world) fn relic_stat(&self, id: &str, base: u8) -> i32 {
        let bonus = self.relic_values().bonus(id, f64::from(base));
        // Mod data can hold any number, and the callers add more to this.
        (bonus.clamp(-STAT_LIMIT, STAT_LIMIT) as i32).saturating_add(self.artifact_stat(id))
    }

    /// Character::recalc_speed_bonus: the bonus comes from the speed after the
    /// mutation factor and is added before that factor applies. `signed` is the
    /// speed without any floor: BN applies the quarter floor only at the end.
    pub(in crate::world) fn relic_speed(
        &self,
        speed: u32,
        signed: impl FnOnce() -> i64,
        factor: f32,
        floor: u32,
    ) -> u32 {
        let values = self.relic_values();
        let artifact = i64::from(self.artifact_speed());
        if values.pair("SPEED") == (0, 0.) && artifact == 0 {
            return speed;
        }
        let signed = signed();
        let shown = ((signed as f32 * factor).round() as i64).max(i64::from(floor));
        let bonus = values.bonus("SPEED", shown as f64);
        let bonus = bonus.clamp(-SPEED_LIMIT, SPEED_LIMIT) as i64;
        signed
            .saturating_add(bonus + artifact)
            .clamp(0, i64::from(u32::MAX)) as u32
    }

    /// armor_enchantment_adjust: it changes the damage before the armor. A
    /// positive value raises it. Returns how much it rose.
    pub(in crate::world) fn relic_protect(&self, unit: &mut DamageUnit) -> u16 {
        let id = format!("ARMOR_{}", damage_suffix(unit.kind));
        let amount = f64::from(unit.amount);
        let mut armor = Term::of(&self.relic_values(), &id);
        // ENCH_BIO_CARBON shares the incoming damage base with every other
        // ARMOR enchantment, even when the survivor carries no relics.
        if self.has_bionic("bio_carbon") {
            armor.multiply -= match unit.kind {
                DamageType::Bash => 0.05,
                DamageType::Cut => 0.10,
                DamageType::Stab => 0.08,
                DamageType::Bullet => 0.15,
                _ => 0.,
            };
        }
        change(unit, armor.add + amount * armor.multiply)
    }

    /// item_armor_enchantment_adjust of one worn layer. Returns how much the
    /// damage rose.
    pub(in crate::world) fn relic_item_armor(&self, armor: u64, unit: &mut DamageUnit) -> u16 {
        let id = format!("ITEM_ARMOR_{}", damage_suffix(unit.kind));
        let amount = f64::from(unit.amount);
        let bonus = self
            .item_passives(armor)
            .map(|passive| passive.values.bonus(&id, amount))
            .sum();
        change(unit, bonus)
    }

    /// The bonuses of a swing with `weapon`, or with bare hands.
    pub(in crate::world) fn relic_melee(&self, weapon: Option<u64>) -> MeleeRelic {
        let mut melee = MeleeRelic::default();
        if !self.relics_count() {
            return melee;
        }
        let all = self.relic_values();
        // Without a character BN can test only the conditions about the item.
        let own: Vec<&Passive> = weapon
            .into_iter()
            .flat_map(|id| self.item_passives(id))
            .filter(|passive| {
                let about_item =
                    |c: &Condition| matches!(c, Condition::Active | Condition::Inactive);
                passive.conditions.iter().all(about_item)
            })
            .collect();
        if all.is_empty() && own.is_empty() {
            return melee;
        }
        for (at, &kind) in DamageType::ALL.iter().enumerate() {
            let name = damage_suffix(kind);
            let damage = format!("MELEE_DAMAGE_{name}");
            melee.damage[at] = match kind {
                DamageType::Bash | DamageType::Cut | DamageType::Stab => {
                    Bonus([Term::of(&all, &damage), Term::default()])
                }
                _ => Bonus::of_weapon(&own, &damage),
            };
            melee.item_penetration[at] =
                Bonus::of_weapon(&own, &format!("ITEM_ARMOR_PENETRATION_{name}"));
            melee.melee_penetration[at] =
                Bonus::of_weapon(&own, &format!("MELEE_ARMOR_PENETRATION_{name}"));
        }
        melee
    }

    /// Bind the effects of one live item type to the saved item rules. Only
    /// what a sum can read is recorded. A later rule that reads more of
    /// `Passive` has to keep this record the same for earlier games.
    pub(in crate::world) fn record_relic_rules(
        &self,
        kind: Item,
        hash: &mut Fingerprint,
    ) -> anyhow::Result<()> {
        if !self.relics_count() {
            return Ok(());
        }
        let passives: Vec<&Passive> = self
            .map
            .catalog()
            .relic_passives(kind)
            .iter()
            .filter(|p| !p.values.is_empty() && !p.conditions.contains(&Condition::Never))
            .collect();
        if !passives.is_empty() {
            hash.record(&("BN relic passives", passives))?;
        }
        if self.in_wave(gates::ITEMS_RELIC_PASSIVE_GRANTS) {
            let grants: Vec<_> = self
                .map
                .catalog()
                .relic_passives(kind)
                .iter()
                .filter(|p| {
                    (!p.mutations.is_empty() || !p.effects.is_empty())
                        && !p.conditions.contains(&Condition::Never)
                })
                .map(|p| (&p.mutations, &p.effects))
                .collect();
            if !grants.is_empty() {
                hash.record(&("BN relic grants", grants))?;
            }
        }
        if self.in_wave(gates::MAGIC_MANA_BONUSES) {
            let mana: Vec<&Values> = self
                .map
                .catalog()
                .relic_passives(kind)
                .iter()
                .filter(|p| !p.mana.is_empty() && !p.conditions.contains(&Condition::Never))
                .map(|p| &p.mana)
                .collect();
            if !mana.is_empty() {
                hash.record(&("BN relic mana", mana))?;
            }
        }
        Ok(())
    }

    /// Whether an active relic, installed bionic, or active effect passive
    /// declares `immune_effects` blocking `id` (BN `src/enchantments/enchantment.cpp:322`).
    pub(in crate::world) fn enchantment_immune_effect(&self, id: &str) -> bool {
        if self.relics_count()
            && self.visit_carried_relics(
                |p| p.immune_effects.contains(id),
                |item| {
                    self.item_passives(item)
                        .any(|p| p.immune_effects.contains(id))
                },
            )
        {
            return true;
        }
        if self.visit_installed_bionic_passives(|p| p.immune_effects.contains(id), |_, _| true) {
            return true;
        }
        self.effect_enchantments_enabled()
            && self.visit_active_effect_passives(|p| p.immune_effects.contains(id), |_| true)
    }

    /// Whether `RELIC_IMMUNE_EFFECTS` currently blocks status effect `id`
    /// through an active relic, installed bionic, or active effect passive.
    pub fn relic_blocks_effect(&self, id: &str) -> bool {
        self.in_wave(gates::RELIC_IMMUNE_EFFECTS) && self.enchantment_immune_effect(id)
    }

    /// Whether an active relic, installed bionic, or active effect passive
    /// declares `flag` in `flags` (BN `src/enchantments/enchantment.cpp` `has_flag`).
    pub(in crate::world) fn has_enchantment_flag(&self, flag: &str) -> bool {
        if self.relics_count()
            && self.visit_carried_relics(
                |p| p.flags.contains(flag),
                |item| self.item_passives(item).any(|p| p.flags.contains(flag)),
            )
        {
            return true;
        }
        if self.visit_installed_bionic_passives(|p| p.flags.contains(flag), |_, _| true) {
            return true;
        }
        self.effect_enchantments_enabled()
            && self.visit_active_effect_passives(|p| p.flags.contains(flag), |_| true)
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
        let mana_ok = self.in_wave(gates::MAGIC_MANA_BONUSES);
        let hit_ok = self.in_wave(gates::RELIC_HIT_EFFECTS);
        let inter_ok = self.in_wave(gates::RELIC_INTERMITTENT_ACTIVATION);
        let emit_ok = self.in_wave(gates::RELIC_EMITTER);
        let immune_ok = self.in_wave(gates::RELIC_IMMUNE_EFFECTS);
        let fire_flag_ok = self.in_wave(gates::ENCHANTMENT_FIRE_FIELD_IMMUNE);
        let move_ok = self.in_wave(gates::ENCHANTMENT_MOVE_COST);
        let clair_ok = self.in_wave(gates::ENCHANTMENT_CLAIRVOYANCE);
        let names: BTreeSet<&str> = passives
            .iter()
            .flat_map(|passive| {
                passive.unsupported.iter().filter(move |name| {
                    !(mana_ok
                        && matches!(name.as_str(), "MANA_CAP" | "MANA_REGEN")
                        && passive.mana.has(name))
                        && !(hit_ok
                            && ((*name == "hit_you_effect" && !passive.hit_you.is_empty())
                                || (*name == "hit_me_effect" && !passive.hit_me.is_empty())))
                        && !(inter_ok
                            && *name == "intermittent_activation"
                            && !passive.intermittent.is_empty())
                        && !(emit_ok && *name == "emitter" && !passive.emitters.is_empty())
                        && !(immune_ok
                            && *name == "immune_effects"
                            && !passive.immune_effects.is_empty())
                        && !(fire_flag_ok
                            && *name == "flags"
                            && !passive.flags.is_empty()
                            && passive.flags.iter().all(|f| f == "FIRE_FIELD_IMMUNE"))
                        && !(move_ok && *name == "MOVE_COST" && passive.bonus.has("MOVE_COST"))
                        && !(clair_ok && *name == "CLAIRVOYANCE" && passive.clairvoyance > 0)
                })
            })
            .map(String::as_str)
            .collect();
        names.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::{BodyPart, Catalog, DamageType, DamageUnit, MapSpec, Point, Survivor, Wave, World};
    use serde_json::json;

    fn starter<'a>(data: &'a Catalog, implants: &[&str]) -> anyhow::Result<World<'a>> {
        let map: MapSpec = serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"}))?;
        let mut world = World::new(map.build(data)?, Point { x: 0, y: 0 })?;
        world.enable_wave(Wave::CURRENT)?;
        world.set_survivor(Survivor::new(data))?;
        world.enable_injuries()?;
        world.enable_combat()?;
        world.enable_starting_surgery(implants, 8)?;
        Ok(world)
    }

    fn hit(world: &mut World, kind: DamageType) -> u16 {
        let mut unit = DamageUnit {
            kind,
            amount: 100,
            penetration: 0,
        };
        world.protect(BodyPart::Torso, &mut unit, None, 100);
        unit.amount
    }

    /// Strike an unpowered starter in a catalog without relics. The filament
    /// protects against four physical kinds, including stabs, and nothing else.
    #[test]
    fn carbon_filament_protects_without_power_or_relics() -> anyhow::Result<()> {
        let records = json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
            {"type":"bionic","id":"bio_carbon","enchantments":["ENCH_BIO_CARBON"]}
        ]);
        let mut data = Catalog::from_json(&records.to_string())?;
        data.enable_implant_rules();
        let mut ordinary = starter(&data, &[])?;
        let mut world = starter(&data, &["bio_carbon"])?;
        assert_eq!(world.bionic_power_j(), 0);
        assert!(!world.bionic_active("bio_carbon"));
        for kind in DamageType::ALL {
            assert_eq!(
                hit(&mut ordinary, kind),
                100,
                "{kind:?} without the implant"
            );
            let expected = match kind {
                DamageType::Bash => 95,
                DamageType::Cut => 90,
                DamageType::Stab => 92,
                DamageType::Bullet => 85,
                _ => 100,
            };
            assert_eq!(hit(&mut world, kind), expected, "{kind:?}");
        }
        Ok(())
    }

    /// A vest with an armor enchantment distinguishes additive percentages
    /// from successive reductions. Both percentages apply before the vest.
    #[test]
    fn carbon_filament_adds_to_relics_before_clothing() -> anyhow::Result<()> {
        let records = json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
            {"type":"bionic","id":"bio_carbon","enchantments":["ENCH_BIO_CARBON"]},
            {"type":"ARMOR","id":"vest","covers":["torso"],"coverage":100,
             "material_thickness":1,"resistance":{"bullet":10},
             "relic_data":{"passive_effects":[{"conditions":["WORN"],
              "values":[{"value":"ARMOR","multiply":-0.2}]}]}}
        ]);
        let mut data = Catalog::from_json(&records.to_string())?;
        data.enable_implant_rules();
        let mut world = starter(&data, &["bio_carbon"])?;
        let vest = world.give_starting_item(data.item_kind("vest").unwrap())?;
        world.apply(crate::Action::ToggleInstance(vest));
        assert!(world.worn_armor_ids().any(|id| id == vest));
        assert_eq!(hit(&mut world, DamageType::Bullet), 55);
        Ok(())
    }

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

    /// Checks: a melee value with an added and a multiplied part gives BN's
    /// whole number. Why: BN computes add + base * multiply and truncates once;
    /// a factor computed back from two sums gives one point less. How: the
    /// numbers of ENCH_CVD_MACHINE and a second pair.
    #[test]
    fn a_melee_term_keeps_the_factor_exact() {
        for (add, multiply, base, expected) in [(1, 0.2, 5., 7.), (10, 0.35, 20., 37.)] {
            let data = json!([{"type":"terrain","id":"floor","name":"floor","symbol":".",
                    "move_cost":2},
                {"type":"GENERIC","id":"charm","relic_data":{"passive_effects":[{"values":[
                    {"value":"MELEE_DAMAGE_CUT","add":add,"multiply":multiply}]}]}}]);
            let data = Catalog::from_json(&data.to_string()).unwrap();
            let passive = &data.relic_passives(data.item_kind("charm").unwrap())[0];
            let term = super::Term::of(&passive.values, "MELEE_DAMAGE_CUT");
            let bonus = super::Bonus([term, Default::default()]);
            assert_eq!(bonus.apply(base), expected, "{add} {multiply}");
        }
    }

    /// Checks: huge numbers of mod data neither panic nor wrap. Why: the sums
    /// with them are plain integers. How: a charm with the largest strength
    /// and a giant speed factor.
    #[test]
    fn huge_relic_numbers_stay_bounded() {
        let data = json!([{"type":"terrain","id":"floor","name":"floor","symbol":".",
                "move_cost":2},
            {"type":"GENERIC","id":"charm","relic_data":{"passive_effects":[{"values":[
                {"value":"STRENGTH","add":2147483647},
                {"value":"DEXTERITY","add":2147483647},
                {"value":"SPEED","multiply":1e30}]}]}}]);
        let data = Catalog::from_json(&data.to_string()).unwrap();
        let map: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
        let mut w = World::new(map.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        let charm = data.item_kind("charm").unwrap();
        w.place_item(Point { x: 1, y: 0 }, charm, 1).unwrap();
        w.apply(crate::Action::Step(crate::Direction::East));
        let survivor = w.spell_survivor().unwrap();
        assert_eq!((survivor.strength, survivor.dexterity), (100, 100));
        assert!(w.speed() > 1_000_000);
    }

    /// Checks: BN adds the buff before the weapon's factor for stab and after
    /// it for cut. Why: roll_stab_damage and roll_cut_damage differ. How: a
    /// factor of 2, no penetration of the attack and a buff of 10.
    #[test]
    fn the_buff_penetration_is_multiplied_for_stab_alone() {
        use super::MeleeRelic;
        use crate::DamageType::{Cut, Stab};
        for (kind, expected) in [(Stab, 20), (Cut, 10)] {
            let relic = MeleeRelic::multiplying_penetration(kind, 1.);
            assert_eq!(relic.penetration(kind, 0, 10), Some(expected));
        }
    }

    /// Checks: an item that the spell rules add after loading keeps its
    /// passive effects. Why: the table is built before these items. How: the
    /// spirit armor of Magical Nights, which a spell conjures.
    #[test]
    fn a_conjured_item_keeps_its_passive_effects() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut data = Catalog::load_for_mission(&root.join("json")).unwrap();
        let mods = root.join("mods/MagicalNights");
        data.load_spells(&mods.join("Spells")).unwrap();
        data.enable_spell_effects(&mods).unwrap();
        let kind = data.item_kind("spirit_armor").expect("conjured item");
        let passives = data.relic_passives(kind);
        assert_eq!(passives.len(), 1);
        assert_eq!(passives[0].values.bonus("ARMOR_HEAT", 10.), -7.);
    }

    /// Checks: installed bionic `"enchantments"` (`MANA_CAP`, `mutations`,
    /// `ench_effects`) apply when their condition matches (always or toggled
    /// `ACTIVE`), vanish when deactivated, and stay inactive before
    /// `gates::BIONIC_ENCHANTMENTS`. Why: `#230` — mod bionics such as
    /// `bio_sneeze_beam`, `bio_temporal_stimulation`, and
    /// `bio_life_sign_suppression` use `"enchantments"`. How: install synthetic
    /// passive + active bionics and check mana cap, granted mutation, and
    /// effect intensity across toggle and pre-gate release `0.233.0`.
    #[test]
    fn installed_bionic_enchantments_apply_mana_mutations_and_effects() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
                {"type":"enchantment","id":"ench_passive_mana","values":[{"value":"MANA_CAP","add":500}]},
                {"type":"enchantment","id":"ench_active_shroud","condition":"ACTIVE",
                 "mutations":["ARCANA_LIFE_SIGN_SUPPRESSION"],
                 "ench_effects":[{"effect":"life_sign_suppression_debuff","intensity":2}]},
                {"type":"mutation","id":"ARCANA_LIFE_SIGN_SUPPRESSION","name":"Suppression"},
                {"type":"bionic","id":"bio_power_storage","capacity":"100 kJ"},
                {"type":"bionic","id":"bio_mana_nose","capacity":"1 kJ","enchantments":["ench_passive_mana"]},
                {"type":"bionic","id":"bio_shroud","flags":["BIONIC_TOGGLED"],
                 "act_cost":"1 kJ","react_cost":"1 kJ","time":1,
                 "enchantments":["ench_active_shroud"]}
            ])
            .to_string(),
        )
        .unwrap();
        let floor = crate::Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let mut w = World::new(
            crate::Map::from_cells(&data, 3, 3, vec![floor; 9]),
            Point { x: 1, y: 1 },
        )
        .unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_bionics(
            &["bio_power_storage", "bio_mana_nose", "bio_shroud"],
            50_000,
        )
        .unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_magic(8, &[]).unwrap();

        assert_eq!(w.max_mana(), 1500);
        assert!(!w.has_mutation("ARCANA_LIFE_SIGN_SUPPRESSION"));
        assert_eq!(
            w.relic_effect_intensity("life_sign_suppression_debuff"),
            None
        );

        w.set_bionic("bio_shroud", true).unwrap();
        assert!(w.bionic_active("bio_shroud"));
        assert!(w.has_mutation("ARCANA_LIFE_SIGN_SUPPRESSION"));
        assert_eq!(
            w.relic_effect_intensity("life_sign_suppression_debuff"),
            Some(2)
        );

        w.set_bionic("bio_shroud", false).unwrap();
        assert!(!w.has_mutation("ARCANA_LIFE_SIGN_SUPPRESSION"));
        assert_eq!(
            w.relic_effect_intensity("life_sign_suppression_debuff"),
            None
        );

        // Pre-gate wave neither enables enchantment-only bionics nor applies their passives.
        let mut old = World::new(
            crate::Map::from_cells(&data, 3, 3, vec![floor; 9]),
            Point { x: 1, y: 1 },
        )
        .unwrap();
        old.enable_wave(crate::Wave::of_release("0.233.0").unwrap())
            .unwrap();
        old.set_survivor(Survivor::new(&data)).unwrap();
        assert!(old.enable_bionics(&["bio_shroud"], 50_000).is_err());
        old.enable_bionics(&["bio_power_storage", "bio_mana_nose"], 50_000)
            .unwrap();
        old.enable_injuries().unwrap();
        old.enable_combat().unwrap();
        old.enable_magic(8, &[]).unwrap();
        assert_eq!(old.max_mana(), 1000);
    }

    /// Checks: `BONUS_DODGE` and `CLIMATE_CONTROL*` worn relic enchantments
    /// apply bonus dodge attempts and per-part temperature correction toward
    /// 37.0 C (5 legacy units = 1 centi_c), and stay inactive on a pre-gate
    /// release (`0.233.0`). Why: `#283` and `#284`.
    /// How: equip a worn relic with `BONUS_DODGE` +2, `CLIMATE_CONTROL` +750,
    /// and `CLIMATE_CONTROL_COOLING_TORSO` +1000, then check values and clamp.
    #[test]
    fn bonus_dodge_and_climate_control_apply_from_worn_relics() {
        use crate::world::environment::ThermalPart;
        let data = Catalog::from_json(
            &serde_json::json!([
                {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                {
                    "type":"ARMOR",
                    "id":"test_climate_cloak",
                    "name":"climate cloak",
                    "description":"x",
                    "weight":"500 g",
                    "volume":"1 L",
                    "covers":["torso"],
                    "coverage":100,
                    "relic_data":{"passive_effects":[
                        {"conditions":["WORN"],"values":[
                            {"value":"BONUS_DODGE","add":2},
                            {"value":"CLIMATE_CONTROL","add":750},
                            {"value":"CLIMATE_CONTROL_COOLING_TORSO","add":1000}
                        ]}
                    ]}
                }
            ])
            .to_string(),
        )
        .unwrap();
        let floor = crate::Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let build = |wave| {
            let mut w = World::new(
                crate::Map::from_cells(&data, 3, 3, vec![floor; 9]),
                Point { x: 1, y: 1 },
            )
            .unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            let cloak = w
                .give_starting_item(data.item_kind("test_climate_cloak").unwrap())
                .unwrap();
            w.apply(crate::Action::ToggleInstance(cloak));
            assert!(w.worn_armor_ids().any(|id| id == cloak));
            w
        };
        let w = build(crate::Wave::CURRENT);
        assert_eq!(w.relic_bonus_dodges(), 2);
        let cc = w.relic_climate_control().expect("climate control active");
        assert_eq!(cc.adjust(ThermalPart::Torso, 4200), 3850);
        assert_eq!(cc.adjust(ThermalPart::ArmL, 4200), 4050);
        assert_eq!(cc.adjust(ThermalPart::Torso, 3800), 3700);
        assert_eq!(cc.adjust(ThermalPart::Torso, 3200), 3350);

        let old = build(crate::Wave::of_release("0.233.0").unwrap());
        assert_eq!(old.relic_bonus_dodges(), 0);
        assert!(old.relic_climate_control().is_none());
    }

    /// Checks: active status effect `base_enchantments` (including `copy-from`
    /// inheritance) apply `ARMOR_*`, `CLIMATE_CONTROL_*`, `hit_you_effect`,
    /// and `hit_me_effect` on `Wave::CURRENT` and stay inert on pre-gate
    /// `0.241.0`. Why: `#397` (`Arcana_BN/effects.json` + vanilla
    /// `effects.json`). How: load synthetic effects + spells, apply via
    /// `take_dose`, and exercise `relic_protect`, `relic_climate_control`,
    /// and both hit-effect triggers across current and `0.241.0` waves.
    #[test]
    fn effect_base_enchantments_apply_armor_climate_and_hit_effects() {
        use crate::world::environment::ThermalPart;
        let data = Catalog::from_json(
            &serde_json::json!([
                {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                {"type":"MONSTER","id":"dummy","name":"dummy","default_faction":"zombie","aggression":100,"morale":100,"hp":100,"speed":100,"symbol":"Z","color":"green","melee_skill":10,"melee_dice":1,"melee_dice_sides":4,"flags":["SEES"]},
                {"type":"SPELL","id":"zap_hit","name":"Zap","description":"x","effect":"target_attack","energy_source":"NONE","damage_type":"electric","valid_targets":["hostile"],"max_level":5,"min_damage":12,"max_damage":12,"min_range":1,"max_range":3,"base_energy_cost":0,"final_energy_cost":0,"base_casting_time":0,"final_casting_time":0},
                {"type":"SPELL","id":"siphon_mana","name":"Mana","description":"x","effect":"recover_energy","effect_str":"MANA","energy_source":"NONE","valid_targets":["self"],"max_level":5,"min_damage":25,"max_damage":25,"min_range":0,"max_range":0,"base_energy_cost":0,"final_energy_cost":0,"base_casting_time":0,"final_casting_time":0},
                {"type":"effect_type","id":"cold_ward_base","name":["Cold Ward"],
                 "max_duration":"10 m","base_enchantments":[{"values":[{"value":"CLIMATE_CONTROL_HEATING","add":5000}]}]},
                {"type":"effect_type","id":"weed_high","copy-from":"cold_ward_base","name":["Weed High"],
                 "max_duration":"10 m"},
                {"type":"effect_type","id":"downed","name":["Downed"],
                 "max_duration":"10 m","base_enchantments":[
                    {"values":[{"value":"ARMOR_BASH","add":-10},{"value":"ARMOR_CUT","add":-20}]},
                    {"hit_you_effect":[{"id":"siphon_mana","hit_self":true}],
                     "hit_me_effect":[{"id":"zap_hit"}]}
                 ]}
            ])
            .to_string(),
        )
        .unwrap();
        let build = |wave| {
            let floor = crate::Cell {
                terrain: data.terrain("t_floor").unwrap(),
                furniture: None,
            };
            let mut w = World::new(
                crate::Map::from_cells(&data, 3, 3, vec![floor; 9]),
                Point { x: 1, y: 1 },
            )
            .unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_needs().unwrap();
            w.enable_disease_progression().unwrap();
            w.enable_parasites().unwrap();
            w.enable_combat().unwrap();
            w.enable_magic(8, &[]).unwrap();
            w.spawn_monster(Point { x: 2, y: 1 }, "dummy").unwrap();
            let slot = w.zombies[0].spawn_index;
            for id in ["weed_high", "downed"] {
                w.take_dose(crate::Dose {
                    id,
                    seconds: 120,
                    ..Default::default()
                })
                .unwrap();
            }
            (w, slot)
        };
        let (mut w, slot) = build(crate::Wave::CURRENT);
        let mut bash = DamageUnit {
            kind: DamageType::Bash,
            amount: 25,
            penetration: 0,
        };
        w.relic_protect(&mut bash);
        assert_eq!(bash.amount, 15);
        let cc = w.relic_climate_control().expect("climate control active");
        assert_eq!(cc.adjust(ThermalPart::Torso, 3000), 3700);
        w.set_mana_for_test(100);
        w.trigger_hit_you_effects(slot, Point { x: 2, y: 1 });
        assert_eq!(w.mana(), 125);
        w.trigger_hit_me_effects(slot);
        assert!(w.zombies[0].hp < 100);

        let (mut old, oslot) = build(crate::Wave::of_release("0.241.0").unwrap());
        let mut obash = DamageUnit {
            kind: DamageType::Bash,
            amount: 25,
            penetration: 0,
        };
        old.relic_protect(&mut obash);
        assert_eq!(obash.amount, 25);
        assert!(old.relic_climate_control().is_none());
        old.set_mana_for_test(100);
        old.trigger_hit_you_effects(oslot, Point { x: 2, y: 1 });
        old.trigger_hit_me_effects(oslot);
        assert_eq!(old.mana(), 100);
        assert_eq!(old.zombies[0].hp, 100);
    }

    /// Checks: relic-granted `ench_effects` apply their `base_enchantments`
    /// (`#439`), `MOVE_COST` modifies `movement_cost` with `min_move_cost`
    /// clamping, `CLAIRVOYANCE` sees through walls/darkness within range,
    /// `effect_display_name` returns level names, and all three stay inert
    /// (with `MOVE_COST`/`CLAIRVOYANCE` still listed unsupported) on `0.248.0`.
    /// Why: unblocks `Arcana_BN` (`moonstone_fang_on`, `somen_clairvoyance`,
    /// `halo_flute`), `MagicalNights` (`ench_windrun`), and `Aftershock`.
    /// How: build a small catalog with a wall at `x=1`, equip/wield relics,
    /// and compare `Wave::CURRENT` against `Wave::of_release("0.248.0")`.
    #[test]
    fn relic_ench_effects_move_cost_and_clairvoyance_apply_only_in_wave() {
        use crate::world::environment::ThermalPart;
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"terrain","id":"wall","name":"wall","symbol":"#","move_cost":0},
                {"type":"effect_type","id":"cold_ward","name":["Ward Against Cold"],
                 "base_enchantments":[{"values":[{"value":"CLIMATE_CONTROL_HEATING","add":5000}]}]},
                {"type":"effect_type","id":"clair_eff","name":["Clairvoyance"],
                 "base_enchantments":[{"values":[{"value":"CLAIRVOYANCE","max":5}]}]},
                {"type":"GENERIC","id":"fang_on","name":{"str":"fang on"},"volume":"250 ml","weight":"160 g",
                 "relic_data":{"passive_effects":[{"conditions":["WIELD"],"values":[{"value":"CLIMATE_CONTROL_HEATING","add":1500}],"ench_effects":[{"effect":"cold_ward","intensity":1}]}]}},
                {"type":"GENERIC","id":"boots","name":{"str":"boots"},"volume":"250 ml","weight":"160 g",
                 "relic_data":{"passive_effects":[{"conditions":["HELD"],"values":[{"value":"MOVE_COST","add":-25},{"value":"MOVE_COST","multiply":-0.5}]}]}},
                {"type":"GENERIC","id":"eye_charm","name":{"str":"eye charm"},"volume":"250 ml","weight":"160 g",
                 "relic_data":{"passive_effects":[{"conditions":["HELD"],"values":[{"value":"CLAIRVOYANCE","max":3}]}]}},
                {"type":"GENERIC","id":"seer_charm","name":{"str":"seer charm"},"volume":"250 ml","weight":"160 g",
                 "relic_data":{"passive_effects":[{"conditions":["HELD"],"ench_effects":[{"effect":"clair_eff","intensity":1}]}]}}
            ])
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            data.effect_display_name("cold_ward", 1),
            Some("Ward Against Cold")
        );
        assert_eq!(data.effect_display_name("unknown", 1), None);

        let build = |wave| {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": [".#...."],
                "fill_ter": "floor",
                "terrain": { "#": "wall" }
            }))
            .unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w
        };

        // Current wave: cold_ward stacks +5000 on fang_on's +1500 -> +6500 (1300 centi_c).
        let mut w = build(Wave::CURRENT);
        let fang = w
            .give_starting_item(data.item_kind("fang_on").unwrap())
            .unwrap();
        w.wield_starting_item(fang).unwrap();
        let cc = w.relic_climate_control().expect("climate control active");
        assert_eq!(cc.adjust(ThermalPart::Torso, 2400), 3700);
        w.drop_item(fang, 1, Point { x: 0, y: 0 });
        assert!(w.relic_climate_control().is_none());

        // MOVE_COST: base 100 + (-25 + 100 * -0.5) = 25; base 50 + (-25 - 25) clamped to 20.
        let boots = w
            .give_starting_item(data.item_kind("boots").unwrap())
            .unwrap();
        assert!(w.unsupported_relic_values(boots).is_empty());
        assert_eq!(w.movement_cost(100, false, false), 25);
        assert_eq!(w.movement_cost(50, false, false), 20);
        w.drop_item(boots, 1, Point { x: 0, y: 0 });
        assert_eq!(w.movement_cost(100, false, false), 100);

        // CLAIRVOYANCE: range 3 sees through wall at x=1 up to x=3 (not x=4);
        // relic-granted clair_eff (max 5) extends sight to x=5.
        let eye = w
            .give_starting_item(data.item_kind("eye_charm").unwrap())
            .unwrap();
        assert!(w.unsupported_relic_values(eye).is_empty());
        assert_eq!(w.relic_clairvoyance(), 3);
        assert!(w.can_see(Point { x: 3, y: 0 }));
        assert_eq!(w.light_at(Point { x: 3, y: 0 }), 100);
        assert!(!w.can_see(Point { x: 4, y: 0 }));
        let seer = w
            .give_starting_item(data.item_kind("seer_charm").unwrap())
            .unwrap();
        assert_eq!(w.relic_clairvoyance(), 5);
        assert!(w.can_see(Point { x: 5, y: 0 }));
        w.drop_item(seer, 1, Point { x: 0, y: 0 });
        w.drop_item(eye, 1, Point { x: 0, y: 0 });
        assert_eq!(w.relic_clairvoyance(), 0);
        assert!(!w.can_see(Point { x: 3, y: 0 }));

        // Pre-gate 0.248.0: all three stay inert and MOVE_COST/CLAIRVOYANCE stay unsupported.
        let mut old = build(Wave::of_release("0.248.0").unwrap());
        let ofang = old
            .give_starting_item(data.item_kind("fang_on").unwrap())
            .unwrap();
        old.wield_starting_item(ofang).unwrap();
        assert_eq!(
            old.relic_climate_control()
                .unwrap()
                .adjust(ThermalPart::Torso, 2400),
            2700
        );
        let oboots = old
            .give_starting_item(data.item_kind("boots").unwrap())
            .unwrap();
        assert!(old.unsupported_relic_values(oboots).contains(&"MOVE_COST"));
        assert_eq!(old.movement_cost(100, false, false), 100);
        let oeye = old
            .give_starting_item(data.item_kind("eye_charm").unwrap())
            .unwrap();
        assert!(old.unsupported_relic_values(oeye).contains(&"CLAIRVOYANCE"));
        assert_eq!(old.relic_clairvoyance(), 0);
    }

    /// What: enchantment `immune_effects` blocks matching timed effects via
    /// `wards_off` / `dose_at` (`DoseOutcome::Immune`), clears `"immune_effects"`
    /// from `unsupported_relic_values`, lifts immediately on drop, and stays
    /// inert on pre-gate `0.265.0`.
    /// Why: `architect_cube` (`blind`) and `TEST_DATA/relics.jsonc`
    /// (`antitoxin`) rely on `immune_effects` (BN `src/enchantments/enchantment.cpp:322`).
    /// How: carry a relic granting `immune_effects: ["blind", "deaf"]` across
    /// `Wave::CURRENT` and `0.265.0`, call `wards_off` and `dose_at`, then drop.
    #[test]
    fn immune_effects_blocks_timed_doses_and_respects_wave() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
                {"type":"effect_type","id":"blind","name":["Blind"],"max_duration":"10 m"},
                {"type":"effect_type","id":"deaf","name":["Deaf"],"max_duration":"10 m"},
                {"type":"TOOL","id":"ward_charm","name":"ward charm","symbol":";","weight":"100 g","volume":"100 ml",
                 "relic_data":{"passive_effects":[
                    {"conditions":["HELD"],"immune_effects":["blind","deaf"]}
                 ]}}
            ])
            .to_string(),
        )
        .unwrap();
        let make = |wave: Wave| {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_needs().unwrap();
            w.enable_disease_progression().unwrap();
            w.enable_parasites().unwrap();
            let id = w
                .give_starting_item(data.item_kind("ward_charm").unwrap())
                .unwrap();
            (w, id)
        };

        let (mut old, oid) = make(Wave::of_release("0.265.0").unwrap());
        assert_eq!(old.unsupported_relic_values(oid), vec!["immune_effects"]);
        assert!(!old.wards_off("deaf"));
        let res = old
            .dose_at(
                crate::Dose {
                    id: "blind",
                    seconds: 30,
                    part: None,
                    intensity: 1,
                },
                0,
            )
            .unwrap();
        assert_ne!(res, crate::DoseOutcome::Immune);

        let (mut cur, cid) = make(Wave::CURRENT);
        assert!(cur.unsupported_relic_values(cid).is_empty());
        assert!(cur.wards_off("deaf"));
        let res = cur
            .dose_at(
                crate::Dose {
                    id: "blind",
                    seconds: 30,
                    part: None,
                    intensity: 1,
                },
                0,
            )
            .unwrap();
        assert_eq!(res, crate::DoseOutcome::Immune);
        cur.drop_item(cid, 1, Point { x: 0, y: 0 });
        assert!(!cur.wards_off("deaf"));
        let after = cur
            .dose_at(
                crate::Dose {
                    id: "blind",
                    seconds: 30,
                    part: None,
                    intensity: 1,
                },
                0,
            )
            .unwrap();
        assert_ne!(after, crate::DoseOutcome::Immune);
    }

    /// What: `FIRE_FIELD_IMMUNE` declared in `relic_data.passive_effects.flags`
    /// blocks both `FieldKind::Fire` exposure and `FieldKind::FlameBurst`
    /// contact damage in `ENCHANTMENT_FIRE_FIELD_IMMUNE`, clears `"flags"`
    /// from `unsupported_relic_values` only when all flags on that passive are
    /// supported, lifts immediately on drop, and leaves pre-gate `0.269.0`
    /// saves unchanged.
    /// Why: BN checks `has_enchantment_flag(ench_flag_FIRE_FIELD_IMMUNE)` for
    /// fire fields instead of hardcoding `bio_heatsink` and `rm13_armor_on`.
    /// How: hold a pure `FIRE_FIELD_IMMUNE` charm and a mixed-flag charm in
    /// `Wave::of_release("0.269.0")` vs `Wave::CURRENT` on a burning tile.
    #[test]
    fn fire_field_immune_flag_protects_and_respects_wave() {
        let mut rows = vec![
            json!({"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]}),
            json!({"type":"TOOL","id":"ember_charm","name":"ember charm","symbol":"]","weight":"100 g","volume":"100 ml",
                   "relic_data":{"passive_effects":[{"conditions":["HELD"],"flags":["FIRE_FIELD_IMMUNE"]}]}}),
            json!({"type":"TOOL","id":"mixed_charm","name":"mixed charm","symbol":"]","weight":"100 g","volume":"100 ml",
                   "relic_data":{"passive_effects":[{"conditions":["HELD"],"flags":["FIRE_FIELD_IMMUNE","UNDERWATER_SIGHT"]}]}}),
        ];
        let fields: serde_json::Value =
            serde_json::from_str(include_str!("../../../../data/json/field_type.json")).unwrap();
        for f in fields.as_array().unwrap() {
            if matches!(
                f["id"].as_str(),
                Some("fd_fire" | "fd_flame_burst" | "fd_water" | "fd_cold_air2")
            ) {
                rows.push(f.clone());
            }
        }
        let data = Catalog::from_json(&serde_json::Value::Array(rows).to_string()).unwrap();
        let map: MapSpec =
            serde_json::from_value(json!({"rows":["."],"fill_ter":"t_dirt"})).unwrap();
        let make = |wave: Wave| {
            let mut w = World::new(map.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.seed_combat(42);
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_needs().unwrap();
            w.enable_mobility(2).unwrap();
            w.enable_environment(crate::Calendar::default(), 4).unwrap();
            w.enable_thermoregulation().unwrap();
            w.enable_radiation(0).unwrap();
            w.enable_hazard_fields().unwrap();
            let id = w
                .give_starting_item(data.item_kind("ember_charm").unwrap())
                .unwrap();
            (w, id)
        };

        let (mut old, oid) = make(Wave::of_release("0.269.0").unwrap());
        assert_eq!(old.unsupported_relic_values(oid), vec!["flags"]);
        old.add_field(Point { x: 0, y: 0 }, crate::FieldKind::Fire, 3)
            .unwrap();
        assert_eq!(old.contact_intensity(crate::FieldKind::Fire), 3);
        old.add_field(Point { x: 0, y: 0 }, crate::FieldKind::FlameBurst, 1)
            .unwrap();
        old.advance_time(100).unwrap();
        assert!(old.damage_taken() > 0);

        let (mut cur, cid) = make(Wave::CURRENT);
        assert!(cur.unsupported_relic_values(cid).is_empty());
        let mid = cur
            .give_starting_item(data.item_kind("mixed_charm").unwrap())
            .unwrap();
        assert_eq!(cur.unsupported_relic_values(mid), vec!["flags"]);
        cur.add_field(Point { x: 0, y: 0 }, crate::FieldKind::Fire, 3)
            .unwrap();
        assert_eq!(cur.contact_intensity(crate::FieldKind::Fire), 0);
        cur.add_field(Point { x: 0, y: 0 }, crate::FieldKind::FlameBurst, 1)
            .unwrap();
        cur.advance_time(100).unwrap();
        assert_eq!(cur.damage_taken(), 0);
        cur.drop_item(cid, 1, Point { x: 0, y: 0 });
        cur.drop_item(mid, 1, Point { x: 0, y: 0 });
        assert_eq!(cur.contact_intensity(crate::FieldKind::Fire), 3);
        cur.advance_time(100).unwrap();
        assert!(cur.damage_taken() > 0);
    }
}
