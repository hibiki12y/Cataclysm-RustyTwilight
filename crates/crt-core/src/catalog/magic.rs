//! BN spell definitions. Optional spell packs can be added before creating
//! a world, independently of terrain, monster and profession data.

mod chains;
mod classes;
mod coverage;
mod progression;
use super::{Catalog, DamageType, OptionFault, Wanted};
use anyhow::{ensure, Result};
pub use coverage::{Rite, RiteMutation};
pub(crate) use progression::Followup;
pub use progression::{SpellRules, SpellShape};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum SpellEnergy {
    None,
    Mana,
    Stamina,
    Bionic,
    Health,
    Pain,
    Fatigue,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum SpellEffect {
    Attack(DamageType),
    Heal,
    Recover(SpellEnergy),
    Noise,
    Enchant,
    Create,
    Summon,
    Teleport,
    Blink,
    Redistribute,
    Transform,
    Push,
    Dash,
    Swap,
    /// Cast random entries of the list of extra spells instead.
    Wonder,
    /// Not a hit on a target. See [`Rite`].
    Rite,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct Scale {
    base: i32,
    limit: i32,
    inc: f64,
}
impl Scale {
    fn read(row: &Value, start: &str, finish: &str, inc: &str) -> Result<Self> {
        let integer = |k: &str, default| {
            row.get(k)
                .map_or(Ok(default), |v| serde_json::from_value(v.clone()))
        };
        let base = integer(start, 0)?;
        let limit = integer(finish, base)?;
        let inc = row
            .get(inc)
            .map_or(Ok(0.), |v| serde_json::from_value(v.clone()))?;
        Ok(Self { base, limit, inc })
    }
    fn at(self, level: u8) -> i32 {
        let v = self
            .base
            .saturating_add((self.inc * f64::from(level)).round() as i32);
        v.clamp(self.base.min(self.limit), self.base.max(self.limit))
    }
}

#[derive(Debug, Serialize)]
pub struct Spell {
    pub id: String,
    #[serde(skip)]
    original: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules: Option<SpellRules>,
    pub level_cap: u8,
    pub source: SpellEnergy,
    pub effect: Option<SpellEffect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rite: Option<Rite>,
    #[serde(skip_serializing_if = "Option::is_none")]
    accuracy: Option<Scale>,
    pub targets: BTreeSet<String>,
    pub flags: BTreeSet<String>,
    pub projectile: bool,
    pub scale_int: bool,
    pub scale_str: bool,
    pub scale_dex: bool,
    pub leg_threshold: u32,
    pub arm_threshold: u32,
    energy: Scale,
    time: Scale,
    power: Scale,
    range: Scale,
    radius: Scale,
    pierce: Scale,
}

fn energy(name: &str) -> Option<SpellEnergy> {
    match name {
        "MANA" => Some(SpellEnergy::Mana),
        "STAMINA" => Some(SpellEnergy::Stamina),
        "BIONIC" => Some(SpellEnergy::Bionic),
        "NONE" => Some(SpellEnergy::None),
        _ => None,
    }
}
fn damage(name: &str) -> Option<DamageType> {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "fire" => Some(DamageType::Heat),
        "psi" => Some(DamageType::Psi),
        "bio" => Some(DamageType::Biological),
        _ => DamageType::ALL.into_iter().find(|k| k.id() == lower),
    }
}
impl Spell {
    /// The record as BN wrote it.
    pub(crate) fn row(&self) -> &Value {
        &self.original
    }

    /// Scaled BN `min_duration`/`max_duration`/`duration_increment` in moves.
    pub(crate) fn duration_moves(&self, level: u8) -> u64 {
        let min = self.original["min_duration"].as_i64().unwrap_or(0);
        let max = self.original["max_duration"].as_i64().unwrap_or(min);
        let inc = self.original["duration_increment"].as_f64().unwrap_or(0.0);
        let raw = (min as f64 + inc * f64::from(level)).round() as i64;
        raw.clamp(min.min(max), min.max(max)).max(0) as u64
    }

    /// The shortest and the longest time in moves, as BN's `duration` rolls it.
    pub(crate) fn duration_span(&self, level: u8) -> (u64, u64) {
        let moves = self.duration_moves(level);
        let limit = self.original["max_duration"].as_u64().unwrap_or(moves);
        if self.flags.contains("RANDOM_DURATION") {
            (moves.min(limit), moves.max(limit))
        } else {
            (moves, moves)
        }
    }

    /// A spell trap can still deal its immediate hit when its secondary
    /// effect or field cannot be cast by the player.
    pub(crate) fn trap_damage(&self) -> Option<DamageType> {
        if self.original["effect"] != "target_attack" {
            return None;
        }
        damage(self.original["damage_type"].as_str()?)
    }

    pub(crate) fn trap_fire(&self) -> Option<(u8, u16)> {
        match self.original["field_id"].as_str()? {
            "fd_fire" | "fd_incendiary" => Some((
                self.original["min_field_intensity"].as_u64()?.clamp(1, 3) as u8,
                self.radius(0).min(3),
            )),
            _ => None,
        }
    }

    pub(crate) fn lesson_name(&self) -> &str {
        self.display_name().0
    }

    /// The BN display name and optional gettext context of this spell.
    pub fn display_name(&self) -> (&str, Option<&str>) {
        let name = &self.original["name"];
        let text = name
            .as_str()
            .or_else(|| name["str"].as_str())
            .or_else(|| name["str_sp"].as_str())
            .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
            .unwrap_or(&self.id);
        let context = name["ctxt"].as_str();
        (text, context)
    }

    /// The BN description and optional gettext context of this spell.
    pub fn description(&self) -> Option<(&str, Option<&str>)> {
        let desc = &self.original["description"];
        let text = desc
            .as_str()
            .or_else(|| desc["str"].as_str())
            .or_else(|| desc["str_sp"].as_str())
            .filter(|s| !s.is_empty())?;
        Some((text, desc["ctxt"].as_str()))
    }

    pub(crate) fn lesson_class(&self) -> Option<&str> {
        self.original["spell_class"]
            .as_str()
            .filter(|c| !matches!(*c, "" | "NONE"))
    }

    pub fn supported(&self) -> bool {
        self.effect.is_some()
    }
    pub fn range(&self, level: u8) -> u16 {
        self.range.at(level).clamp(0, 65535) as u16
    }
    pub fn radius(&self, level: u8) -> u16 {
        self.radius.at(level).clamp(0, 65535) as u16
    }
    pub fn penetration(&self, level: u8) -> u16 {
        self.pierce.at(level).clamp(0, 65535) as u16
    }
    /// The chance to hit in percent. Most spells have none and hit cleanly.
    pub fn accuracy(&self, level: u8) -> Option<u8> {
        self.accuracy
            .map(|scale| scale.at(level).clamp(0, 100) as u8)
    }
    pub fn power(&self, level: u8) -> (i32, i32) {
        let p = self.power.at(level);
        if self.flags.contains("RANDOM_DAMAGE") {
            (p.min(self.power.limit), p.max(self.power.limit))
        } else {
            (p, p)
        }
    }
    /// Negative base values with MOD_MELEE_* are multipliers of the
    /// character's current attack, not negative energy or free actions.
    pub(crate) fn weapon_costs(&self, level: u8, stamina: u32, moves: u32) -> (u32, u32) {
        let price = |base: Scale, weapon: u32, flag: &str| {
            let weapon = if self.flags.contains(flag) { weapon } else { 0 };
            if base.base < 0 && weapon > 0 {
                (f64::from(weapon) * base.inc) as u32
            } else {
                weapon.saturating_add_signed(base.at(level))
            }
        };
        (
            price(self.energy, stamina, "MOD_MELEE_STAM"),
            price(self.time, moves, "MOD_MELEE_MOVES"),
        )
    }
    pub fn energy_cost(&self, level: u8) -> u32 {
        self.energy.at(level).max(0) as u32
    }
    pub fn casting_time(&self, level: u8) -> u32 {
        self.time.at(level).max(0) as u32
    }

    pub(super) fn read(row: &Value) -> Result<Self> {
        let id = super::optional::id(row)?.to_owned();
        let values = |k: &str| {
            row.get(k).map_or_else(
                || Ok(BTreeSet::new()),
                |v| serde_json::from_value::<BTreeSet<String>>(v.clone()),
            )
        };
        let flags = values("flags")?;
        let targets = values("valid_targets")?;
        let cost = Scale::read(
            row,
            "base_energy_cost",
            "final_energy_cost",
            "energy_increment",
        )?;
        let time = Scale::read(
            row,
            "base_casting_time",
            "final_casting_time",
            "casting_time_increment",
        )?;
        let power = Scale::read(row, "min_damage", "max_damage", "damage_increment")?;
        let source = energy(row["energy_source"].as_str().unwrap_or("NONE"));
        let projectile = row["effect"] == "projectile_attack";
        let mut effect = match row["effect"].as_str() {
            Some("target_attack" | "projectile_attack")
                if power.base > 0 && targets.contains("hostile") =>
            {
                damage(row["damage_type"].as_str().unwrap_or("true")).map(SpellEffect::Attack)
            }
            Some("target_attack") if power.base < 0 && targets.contains("self") => {
                Some(SpellEffect::Heal)
            }
            Some("recover_energy") if targets.contains("self") => {
                energy(row["effect_str"].as_str().unwrap_or(""))
                    .filter(|x| *x != SpellEnergy::None)
                    .map(SpellEffect::Recover)
            }
            Some("noise")
                if power.base > 0 && (targets.contains("self") || targets.contains("ground")) =>
            {
                Some(SpellEffect::Noise)
            }
            _ => None,
        };
        if source.is_none()
            || cost.base < 0
            || time.base < 0
            || row.get("extra_effects").is_some()
            || row.get("spell_components").is_some()
            || row.get("field_id").is_some()
            || [
                "RANDOM_AOE",
                "RANDOM_TARGET",
                "MOD_MELEE_STAM",
                "MOD_MELEE_DAMAGE",
                "MOD_MELEE_MOVES",
            ]
            .iter()
            .any(|f| flags.contains(*f))
            || matches!(effect, Some(SpellEffect::Attack(_))) && row.get("effect_str").is_some()
        {
            effect = None;
        }
        let number = |k: &str, n: u32| {
            row.get(k)
                .map_or(Ok(n), |v| serde_json::from_value(v.clone()))
        };
        Ok(Self {
            id,
            original: row.clone(),
            rules: None,
            source: source.unwrap_or(SpellEnergy::None),
            effect,
            rite: None,
            accuracy: None,
            targets,
            flags,
            projectile,
            scale_int: row["scale_int"] == true,
            scale_str: row["scale_str"] == true,
            scale_dex: row["scale_dex"] == true,
            level_cap: u8::try_from(number("max_level", 0)?)?,
            leg_threshold: number("leg_encumbrance_threshold", 20)?,
            arm_threshold: number("arm_encumbrance_threshold", 20)?,
            energy: cost,
            time,
            power,
            range: Scale::read(row, "min_range", "max_range", "range_increment")?,
            radius: Scale::read(row, "min_aoe", "max_aoe", "aoe_increment")?,
            pierce: Scale::read(row, "min_pierce", "max_pierce", "pierce_increment")?,
        })
    }
}

#[derive(Debug, Serialize)]
pub(super) struct MagicRules {
    pub(super) spells: BTreeMap<String, Spell>,
    #[serde(skip_serializing_if = "Option::is_none")]
    progression: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    teachers: Option<BTreeMap<String, classes::SpellClass>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    transformations: BTreeMap<String, Value>,
    /// Mod transforms are bound by the item spell that actually uses them.
    #[serde(skip)]
    pub(super) item_transforms: BTreeMap<String, Value>,
    /// Spells of later waves. Only a world of such a wave records them.
    #[serde(skip)]
    later: coverage::Roster,
    flat: bool,
    hours: u32,
    rate: u32,
    scaling: u32,
}
impl Default for MagicRules {
    fn default() -> Self {
        Self {
            spells: BTreeMap::new(),
            progression: None,
            teachers: None,
            transformations: BTreeMap::new(),
            item_transforms: BTreeMap::new(),
            later: coverage::Roster::default(),
            flat: false,
            hours: 8,
            rate: 100,
            scaling: 10,
        }
    }
}
impl MagicRules {
    pub(super) fn option(&mut self, name: &str, value: &Value) -> Result<(), OptionFault> {
        let number = |min| {
            let n = value.as_u64().and_then(|n| u32::try_from(n).ok());
            n.filter(|n| *n >= min)
                .ok_or(OptionFault::Value(Wanted::Whole {
                    min: Some(min),
                    max: u32::MAX,
                }))
        };
        match name {
            "MANA_REGEN_HOURS_RATE" => self.hours = number(1)?,
            "MANA_REGEN_FLAT" => self.rate = number(0)?,
            "MANA_REGEN_IS_FLAT" => {
                self.flat = value.as_bool().ok_or(OptionFault::Value(Wanted::Bool))?;
            }
            "MAGIC_STAT_SCALING_PERCENT" => self.scaling = number(0)?,
            _ => {}
        }
        Ok(())
    }
}

impl Catalog {
    pub fn spell(&self, id: &str) -> Option<&Spell> {
        self.magic.spells.get(id)
    }
    /// The spells that BN casts right after this one, each once.
    pub(crate) fn spell_extras<'a>(&'a self, spell: &'a Spell) -> impl Iterator<Item = &'a Spell> {
        let rows = spell.original["extra_effects"].as_array();
        let ids = rows.into_iter().flatten().filter_map(|r| r["id"].as_str());
        ids.filter_map(|id| self.spell(id))
    }
    /// Whether the active catalog enables player magic via spell progression or spellbooks.
    pub fn has_player_magic(&self) -> bool {
        self.spell_progression()
            || self.standalone_item_spells()
            || self
                .item_definitions()
                .any(|it| !it.teaches_spells.is_empty())
    }

    pub fn spells(&self) -> impl ExactSizeIterator<Item = &Spell> {
        self.magic.spells.values()
    }
    pub(crate) fn spell_transform(&self, id: &str) -> Option<&Value> {
        self.magic
            .transformations
            .get(id)
            .or_else(|| self.magic.item_transforms.get(id))
    }
    #[cfg(test)]
    pub(crate) fn set_spell_transform(&mut self, id: &str, row: Value) {
        self.magic.transformations.insert(id.to_owned(), row);
    }
    pub fn arcana_enabled(&self) -> bool {
        self.magic.progression.is_some_and(|v| v >= 2)
    }
    pub fn extended_spells(&self) -> bool {
        self.magic.progression == Some(3)
    }
    pub fn load_spells(&mut self, root: &Path) -> Result<usize> {
        ensure!(
            !self.spell_progression(),
            "load spells before enabling progression"
        );
        let mut entries = BTreeMap::new();
        for row in super::optional::load(root, &super::optional::all(&["SPELL"]))? {
            let s = Spell::read(&row)?;
            entries.insert(s.id.clone(), s);
        }
        let count = entries.len();
        self.magic.spells.extend(entries);
        Ok(count)
    }
    pub(crate) fn magic_hash(&self, open: impl Fn(u16) -> bool) -> Result<u64> {
        let mut h = crate::fingerprint::Fingerprint::new();
        h.record(&self.magic)?;
        if self.spell_teachers_enabled() {
            for spell in self.spells().filter(|s| s.supported()) {
                h.record(&(&spell.id, spell.lesson_class()))?;
            }
        }
        if self.arcana_enabled() {
            for (kind, rules) in &self.climate.fields {
                if kind.requires_arcana() {
                    h.record(&(kind, rules))?;
                }
            }
        }
        for book in self
            .item_definitions()
            .filter(|it| !it.teaches_spells.is_empty())
        {
            h.record(&(&book.id, &book.teaches_spells))?;
        }
        for (spell, learnable) in self.later_spells(open) {
            let product = spell.rules.as_ref().and_then(|r| r.product.as_deref());
            let creature = product.and_then(|id| self.monster_definition(id));
            h.record(&(spell, learnable, creature))?;
            if !learnable && spell.effect == Some(SpellEffect::Transform) {
                h.record(&product.and_then(|id| self.spell_transform(id)))?;
            }
        }
        Ok(h.finish())
    }
    pub(crate) fn mana_rate(&self, maximum: u32) -> (u32, u64) {
        if self.magic.flat {
            (self.magic.rate, 3600)
        } else {
            (maximum, u64::from(self.magic.hours) * 3600)
        }
    }
    pub(crate) fn spell_stat_scale(&self) -> f64 {
        f64::from(self.magic.scaling) / 100.
    }
}
