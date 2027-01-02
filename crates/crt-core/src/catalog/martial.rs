//! Resolve style lists and the technique effects supported by typed melee.

mod buffs;
mod requirements;
mod selection;
use super::{Catalog, DamageType};
use anyhow::{ensure, Context, Result};
pub(crate) use buffs::{Buff, BuffEvent, BuffStat, Scaling};
pub use requirements::TechniqueRequirements;
pub use selection::TechniqueSelection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MartialStyle {
    #[serde(skip)]
    pub(crate) buffs: Vec<Buff>,
    /// Display text does not alter combat rules or earlier save fingerprints.
    #[serde(skip)]
    pub name: String,
    #[serde(skip)]
    pub name_context: Option<String>,
    #[serde(skip)]
    pub description: String,
    #[serde(skip)]
    pub description_context: Option<String>,
    pub id: String,
    pub techniques: Vec<String>,
    #[serde(skip_serializing)]
    pub arm_block_with_bio_armor_arms: bool,
    #[serde(skip_serializing)]
    pub leg_block_with_bio_armor_legs: bool,
    pub arm_block: Option<u8>,
    pub leg_block: Option<u8>,
    pub allow_melee: bool,
    pub weapons: BTreeSet<String>,
    pub strictly_melee: bool,
    #[serde(skip_serializing)]
    pub force_unarmed: bool,
    pub weapon_category: BTreeSet<String>,
    #[serde(skip_deserializing)]
    pub autolearn_melee: Option<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AttackArea {
    Wide,
    Spin,
    Impale,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct TechniqueEffects {
    pub area: Option<AttackArea>,
    pub stun: u8,
    pub down: u8,
    pub disarm: bool,
    pub take_weapon: bool,
    pub critical_only: bool,
    pub(crate) min_cut: u16,
    available: bool,
}

/// How a technique throws, besides its distance. BN ma_technique::load.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Push {
    /// The thrower's point of aim can be this many squares off on each axis.
    pub spread: u8,
    pub powerful: bool,
    pub controlled: bool,
    pub follow: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Technique {
    /// Character checks can be evaluated independently of supported damage effects.
    #[serde(skip)]
    pub(crate) known_requirements: bool,
    #[serde(skip)]
    pub effects: TechniqueEffects,
    #[serde(skip)]
    pub requirements: TechniqueRequirements,
    #[serde(skip)]
    pub selection: TechniqueSelection,
    #[serde(skip)]
    pub name: String,
    #[serde(skip)]
    pub name_context: Option<String>,
    #[serde(skip)]
    pub description: String,
    #[serde(skip)]
    pub description_context: Option<String>,
    pub id: String,
    pub melee: u8,
    pub unarmed: u8,
    pub melee_allowed: bool,
    pub unarmed_allowed: bool,
    pub unarmed_weapons_allowed: bool,
    pub force_unarmed: bool,
    pub dodge_counter: bool,
    pub block_counter: bool,
    pub grab_break: bool,
    pub knockback: u8,
    /// Excluded from `Catalog::art_hash` so released campaigns retain their hash.
    #[serde(skip)]
    pub push: Push,
    pub supported: bool,
    pub cost_percent: u16,
    damage_percent: [u16; 3],
}

impl Technique {
    pub fn damage_percent(&self, kind: DamageType) -> u16 {
        match kind {
            DamageType::Bash => self.damage_percent[0],
            DamageType::Cut => self.damage_percent[1],
            DamageType::Stab => self.damage_percent[2],
            _ => 100,
        }
    }

    /// The most squares that one throw of this technique covers.
    pub fn throw_range(&self) -> u8 {
        let twice_velocity = u32::from(self.knockback) * if self.push.powerful { 25 } else { 20 };
        (twice_velocity / 20).min(u32::from(u8::MAX)) as u8
    }

    pub fn attack(&self) -> bool {
        self.attack_enabled(false)
    }

    pub fn supported_in(&self, advanced: bool) -> bool {
        self.supported || (advanced && self.effects.available)
    }

    /// Conditional techniques are opt-in so older campaigns retain their lists.
    pub fn supported_with_requirements(&self) -> bool {
        self.supported_in(true) || self.requirements.supported
    }

    pub fn attack_enabled(&self, advanced: bool) -> bool {
        self.supported_in(advanced)
            && !self.dodge_counter
            && !self.block_counter
            && !self.grab_break
            && self.cost_percent > 0
    }

    fn read(row: &Value) -> Result<Self> {
        let flag = |k: &str| row[k].as_bool().unwrap_or(false);
        let area = match row["aoe"].as_str() {
            Some("spin") => Some(AttackArea::Spin),
            Some("impale") => Some(AttackArea::Impale),
            Some("wide") => Some(AttackArea::Wide),
            _ => None,
        };
        let min_cut = row["weapon_damage_requirements"]
            .as_array()
            .filter(|v| v.len() == 1 && v[0]["type"] == "cut")
            .and_then(|v| u16::try_from(v[0]["min"].as_u64()?).ok());
        let id = super::optional::id(row)?;
        let raw_name = &row["name"];
        let name = raw_name
            .as_str()
            .or_else(|| raw_name["str"].as_str())
            .or_else(|| raw_name["str_sp"].as_str())
            .unwrap_or(id)
            .to_owned();
        let name_context = raw_name["ctxt"].as_str().map(str::to_owned);
        let description = &row["description"];
        let mut t = Self {
            known_requirements: !flag("strictly_unarmed")
                && row.get("req_flags").is_none()
                && row.get("mutations_required").is_none(),
            requirements: TechniqueRequirements::read(row)?,
            selection: TechniqueSelection::read(row)?,
            name,
            name_context,
            description: description
                .as_str()
                .or_else(|| description["str"].as_str())
                .or_else(|| description["str_sp"].as_str())
                .unwrap_or_default()
                .to_owned(),
            description_context: description["ctxt"].as_str().map(str::to_owned),
            effects: TechniqueEffects {
                area,
                stun: u8::try_from(row["stun_dur"].as_u64().unwrap_or(0))?,
                down: u8::try_from(row["down_dur"].as_u64().unwrap_or(0))?,
                disarm: flag("disarms") || flag("take_weapon"),
                take_weapon: flag("take_weapon"),
                critical_only: flag("crit_tec"),
                min_cut: min_cut.unwrap_or(0),
                available: false,
            },
            id: id.into(),
            melee: 0,
            unarmed: 0,
            melee_allowed: flag("melee_allowed"),
            unarmed_allowed: flag("unarmed_allowed"),
            unarmed_weapons_allowed: row["unarmed_weapons_allowed"].as_bool().unwrap_or(true),
            dodge_counter: flag("dodge_counter"),
            block_counter: flag("block_counter"),
            grab_break: flag("grab_break"),
            force_unarmed: flag("force_unarmed"),
            knockback: whole(row, "knockback_dist", u8::MAX)?,
            push: Push {
                spread: whole(row, "knockback_spread", 8)?,
                powerful: flag("powerful_knockback"),
                controlled: flag("controlled_knockback"),
                follow: flag("knockback_follow"),
            },
            cost_percent: 100,
            damage_percent: [100; 3],
            supported: !["req_buffs", "weapon_categories_allowed", "flat_bonuses"]
                .iter()
                .any(|k| row.get(k).is_some())
                && ![
                    "dummy",
                    "wall_adjacent",
                    "downed_target",
                    "stunned_target",
                    "miss_recovery",
                    "side_switch",
                ]
                .iter()
                .any(|k| flag(k)),
        };
        for req in row["skill_requirements"].as_array().into_iter().flatten() {
            let n = u8::try_from(
                req["level"]
                    .as_u64()
                    .context("invalid technique skill level")?,
            )?;
            match req["name"].as_str() {
                Some("melee") => t.melee = n,
                Some("unarmed") => t.unarmed = n,
                _ => {
                    t.supported = false;
                    t.known_requirements = false;
                }
            }
        }
        for bonus in row["mult_bonuses"].as_array().into_iter().flatten() {
            let Some(n) = bonus["scale"].as_f64() else {
                t.supported = false;
                continue;
            };
            ensure!(n.is_finite(), "invalid technique scale");
            let percent = (n * 100.).round().clamp(0., 1000.) as u16;
            match (bonus["stat"].as_str(), bonus["type"].as_str()) {
                (Some("movecost"), _) => t.cost_percent = percent,
                (Some("damage"), Some("bash")) => t.damage_percent[0] = percent,
                (Some("damage"), Some("cut")) => t.damage_percent[1] = percent,
                (Some("damage"), Some("stab")) => t.damage_percent[2] = percent,
                _ => t.supported = false,
            }
        }
        t.requirements.supported &= t.grab_break
            || t.block_counter
            || t.dodge_counter
            || t.knockback > 0
            || t.cost_percent != 100
            || t.damage_percent != [100; 3]
            || t.effects.stun > 0
            || t.effects.down > 0
            || t.effects.disarm
            || t.effects.area.is_some();
        let effects = &mut t.effects;
        effects.available = t.supported
            && !flag("human_target")
            && (row.get("aoe").is_none() || area.is_some())
            && (row.get("weapon_damage_requirements").is_none() || min_cut.is_some())
            && (!effects.critical_only || t.cost_percent == 100)
            && (effects.area.is_some() || effects.disarm || effects.down > 0 || effects.stun > 0);
        t.supported &= row.get("aoe").is_none()
            && row.get("weapon_damage_requirements").is_none()
            && !effects.critical_only
            && !effects.disarm;
        t.supported &= t.grab_break
            || t.block_counter
            || t.dodge_counter
            || t.knockback > 0
            || t.cost_percent != 100
            || t.damage_percent != [100; 3];
        Ok(t)
    }
}

/// A number without a fraction from 0 to `limit`, 0 when the key is absent.
/// BN writes the spread of a throw as a float.
fn whole(row: &Value, key: &str, limit: u8) -> Result<u8> {
    let Some(value) = row.get(key) else {
        return Ok(0);
    };
    let n = value.as_f64().with_context(|| format!("invalid {key}"))?;
    ensure!(
        n.fract() == 0. && (0. ..=f64::from(limit)).contains(&n),
        "invalid {key} {n}"
    );
    Ok(n as u8)
}

#[derive(Debug, Default, Serialize)]
pub(super) struct MartialArts {
    styles: BTreeMap<String, MartialStyle>,
    techniques: BTreeMap<String, Technique>,
    /// Raw JSON records retained until [`Self::finish`] resolves `copy-from`,
    /// `extend`, and `delete` (`#767`). Skipped from serialization so `art_hash`
    /// stays unchanged for untouched base styles.
    #[serde(skip)]
    raw_styles: BTreeMap<String, Value>,
    #[serde(skip)]
    raw_techniques: BTreeMap<String, Value>,
}

const MARTIAL_STRING_LISTS: &[&str] = &[
    "weapons",
    "weapon_category",
    "techniques",
    "flags",
    "req_flags",
    "req_buffs",
    "mutations_required",
    "weapon_categories_allowed",
];

const MARTIAL_BUFF_LISTS: &[&str] = &[
    "static_buffs",
    "onmove_buffs",
    "onpause_buffs",
    "onhit_buffs",
    "onattack_buffs",
    "ondodge_buffs",
    "onblock_buffs",
    "ongethit_buffs",
    "onmiss_buffs",
    "oncrit_buffs",
    "onkill_buffs",
];

fn ordered_strings(value: &Value) -> Result<Vec<String>> {
    if let Some(name) = value.as_str() {
        return Ok(vec![name.into()]);
    }
    Ok(serde_json::from_value(value.clone())?)
}

fn merge_martial(parent: &Value, child: &mut Value) -> Result<()> {
    let mut clean = parent.clone();
    let object = clean
        .as_object_mut()
        .context("invalid martial art template")?;
    object.remove("extend");
    object.remove("delete");
    super::optional::fill_missing(&clean, child)?;
    for field in MARTIAL_STRING_LISTS {
        let add = child["extend"].get(*field);
        let remove = child["delete"].get(*field);
        if add.is_none() && remove.is_none() {
            continue;
        }
        let mut values: Vec<String> = child
            .get(*field)
            .map(ordered_strings)
            .transpose()?
            .unwrap_or_default();
        if let Some(extra) = add {
            for name in ordered_strings(extra)? {
                if !values.contains(&name) {
                    values.push(name);
                }
            }
        }
        if let Some(deleted) = remove {
            let exclude = super::string_set(deleted)?;
            values.retain(|v| !exclude.contains(v));
        }
        child[*field] = serde_json::to_value(values)?;
    }
    for field in MARTIAL_BUFF_LISTS {
        let add = child["extend"].get(*field);
        let remove = child["delete"].get(*field);
        if add.is_none() && remove.is_none() {
            continue;
        }
        let mut entries = child[*field].as_array().cloned().unwrap_or_default();
        if let Some(extra) = add {
            for item in extra
                .as_array()
                .map_or(std::slice::from_ref(extra), Vec::as_slice)
            {
                if let Some(id) = item["id"].as_str() {
                    if let Some(slot) = entries.iter_mut().find(|e| e["id"].as_str() == Some(id)) {
                        *slot = item.clone();
                        continue;
                    }
                }
                entries.push(item.clone());
            }
        }
        if let Some(deleted) = remove {
            let exclude: BTreeSet<String> = deleted
                .as_array()
                .map_or(std::slice::from_ref(deleted), Vec::as_slice)
                .iter()
                .filter_map(|v| v.as_str().or_else(|| v["id"].as_str()))
                .map(str::to_owned)
                .collect();
            entries.retain(|entry| !entry["id"].as_str().is_some_and(|id| exclude.contains(id)));
        }
        child[*field] = Value::Array(entries);
    }
    Ok(())
}

fn parse_style(row: &Value) -> Result<MartialStyle> {
    let mut style: MartialStyle = serde_json::from_value(row.clone())?;
    style.name = row["name"]
        .as_str()
        .or_else(|| row["name"]["str"].as_str())
        .or_else(|| row["name"]["str_sp"].as_str())
        .unwrap_or(&style.id)
        .to_owned();
    style.name_context = row["name"]["ctxt"].as_str().map(str::to_owned);
    let description = &row["description"];
    style.description = description
        .as_str()
        .or_else(|| description["str"].as_str())
        .or_else(|| description["str_sp"].as_str())
        .unwrap_or_default()
        .to_owned();
    style.description_context = description["ctxt"].as_str().map(str::to_owned);
    style.read_buffs(row)?;
    ensure!(!style.id.is_empty(), "missing martial art id");
    if let Some([requirement]) = row["autolearn"].as_array().map(Vec::as_slice) {
        if requirement[0] == "melee" {
            style.autolearn_melee = requirement[1]
                .as_str()
                .and_then(|s| s.parse().ok())
                .or_else(|| requirement[1].as_u64().and_then(|n| u8::try_from(n).ok()));
        }
    }
    Ok(style)
}

impl MartialArts {
    pub(super) fn add(&mut self, kind: &str, text: &str) -> Result<()> {
        let row: Value = serde_json::from_str(text)?;
        let id = super::optional::id(&row)?.to_owned();
        if kind == "technique" {
            super::optional::insert_revision(&mut self.raw_techniques, id, row)?;
        } else {
            super::optional::insert_revision(&mut self.raw_styles, id, row)?;
        }
        Ok(())
    }

    pub(super) fn finish(
        mut self,
        effect_kinds: &mut BTreeMap<String, super::EffectKind>,
    ) -> Result<Self> {
        let raw_techniques =
            super::optional::inherit(std::mem::take(&mut self.raw_techniques), merge_martial)?;
        for row in raw_techniques.values() {
            if row.get("abstract").is_some() {
                continue;
            }
            let t = Technique::read(row)?;
            self.techniques.insert(t.id.clone(), t);
        }
        let raw_styles =
            super::optional::inherit(std::mem::take(&mut self.raw_styles), merge_martial)?;
        for row in raw_styles.values() {
            if row.get("abstract").is_some() {
                continue;
            }
            super::EffectKind::load_buffs(effect_kinds, row);
            let style = parse_style(row)?;
            self.styles.insert(style.id.clone(), style);
        }
        Ok(self)
    }
}
impl Catalog {
    pub fn martial_style(&self, id: &str) -> Option<&MartialStyle> {
        self.arts.styles.get(id)
    }
    pub fn martial_styles(&self) -> impl ExactSizeIterator<Item = &MartialStyle> {
        self.arts.styles.values()
    }
    pub fn technique(&self, id: &str) -> Option<&Technique> {
        self.arts.techniques.get(id)
    }
    pub fn techniques(&self) -> impl ExactSizeIterator<Item = &Technique> {
        self.arts.techniques.values()
    }
    /// The ids of all martial-art buffs.
    pub fn martial_buff_ids(&self) -> impl Iterator<Item = &str> {
        let buffs = self.arts.styles.values().flat_map(|s| &s.buffs);
        buffs.map(|b| b.id.as_str())
    }
    /// Display name and optional gettext context of a martial-art buff by id.
    pub fn martial_buff_name(&self, id: &str) -> Option<(&str, Option<&str>)> {
        self.arts
            .styles
            .values()
            .flat_map(|s| &s.buffs)
            .find(|b| b.id == id)
            .map(|b| (b.name.as_str(), b.name_context.as_deref()))
    }
    /// `base` with the throwing data of every technique that throws.
    pub(crate) fn knockback_hash(&self, base: u64) -> Result<u64> {
        let mut h = crate::fingerprint::Fingerprint::new();
        h.record(&base)?;
        for t in self.techniques().filter(|t| t.knockback > 0) {
            h.record(&(&t.id, t.push))?;
        }
        Ok(h.finish())
    }

    pub(crate) fn art_hash(&self) -> Result<u64> {
        let mut h = crate::fingerprint::Fingerprint::new();
        h.record(&self.arts)?;
        for d in self
            .item_definitions()
            .filter(|i| !i.weapon_categories.is_empty() || i.martial_art.is_some())
        {
            h.record(&(&d.id, &d.weapon_categories, &d.martial_art, d.study_minutes))?;
        }
        Ok(h.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Mod self-override `martial_art` patches (`copy-from` + `extend` / `delete`)
    /// preserve inherited weapons, techniques, buffs, and description across stacked mods (#767).
    #[test]
    fn martial_art_copy_from_extend_and_delete_preserves_base_style() {
        let records = json!([
            {
                "type": "terrain",
                "id": "t_floor",
                "name": "floor",
                "symbol": ".",
                "move_cost": 2
            },
            {
                "type": "technique",
                "id": "tec_base_lunge",
                "name": "Lunge",
                "melee_allowed": true,
                "mult_bonuses": [{"stat": "damage", "type": "cut", "scale": 1.25}]
            },
            {
                "type": "technique",
                "id": "tec_mod_lunge",
                "copy-from": "tec_base_lunge",
                "name": "Enhanced Lunge",
                "knockback_dist": 2
            },
            {
                "type": "martial_art",
                "id": "style_swordsmanship",
                "name": "Medieval Swordsmanship",
                "description": "European sword art.",
                "weapons": ["broadsword", "arming_sword"],
                "weapon_category": ["LONG_SWORDS"],
                "techniques": ["tec_base_lunge"],
                "static_buffs": [{
                    "id": "buff_sword_static",
                    "name": "Sword Stance",
                    "description": "Ready.",
                    "bonus_blocks": 1
                }]
            },
            {
                "type": "martial_art",
                "id": "style_swordsmanship",
                "copy-from": "style_swordsmanship",
                "name": {"str": "Medieval Swordsmanship"},
                "extend": {"weapons": ["afs_energy_saber_on"]}
            },
            {
                "type": "martial_art",
                "id": "style_swordsmanship",
                "copy-from": "style_swordsmanship",
                "extend": {"weapons": ["gram"], "techniques": ["tec_mod_lunge"]},
                "delete": {"weapons": ["arming_sword"]}
            }
        ]);
        let data = Catalog::from_json(&records.to_string()).unwrap();
        let style = data.martial_style("style_swordsmanship").unwrap();
        assert_eq!(style.description, "European sword art.");
        assert!(style.weapons.contains("broadsword"));
        assert!(style.weapons.contains("afs_energy_saber_on"));
        assert!(style.weapons.contains("gram"));
        assert!(!style.weapons.contains("arming_sword"));
        assert!(style.weapon_category.contains("LONG_SWORDS"));
        assert_eq!(style.techniques, vec!["tec_base_lunge", "tec_mod_lunge"]);
        assert_eq!(style.buffs.len(), 1);
        assert_eq!(style.buffs[0].id, "buff_sword_static");
        let tech = data.technique("tec_mod_lunge").unwrap();
        assert!(tech.melee_allowed);
        assert_eq!(tech.knockback, 2);
        assert_eq!(tech.damage_percent(DamageType::Cut), 125);
    }
}
