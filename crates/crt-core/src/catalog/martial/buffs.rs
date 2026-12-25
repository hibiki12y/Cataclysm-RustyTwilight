//! BN keeps static bonuses and event-driven effects in separate style lists.
//! Keep fixed-point scales in the rules hash, not localized display strings.
use super::{DamageType, MartialStyle};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Default)]
pub(crate) enum BuffEvent {
    #[default]
    Static,
    Move,
    Pause,
    Attack,
    Hit,
    Miss,
    Critical,
    Kill,
    Dodge,
    Block,
    GetHit,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) enum BuffStat {
    Hit,
    Dodge,
    Block,
    Speed,
    Cost,
    Damage(DamageType),
    Penetration(DamageType),
    Armor(DamageType),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) enum Scaling {
    Flat,
    Strength,
    Dexterity,
    Intelligence,
    Perception,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct Bonus {
    pub stat: BuffStat,
    pub scale: i16,
    pub scaling: Scaling,
    pub multiply: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Buff {
    pub id: String,
    #[serde(skip)]
    pub name: String,
    #[serde(skip)]
    pub name_context: Option<String>,
    #[serde(skip_deserializing)]
    pub event: BuffEvent,
    #[serde(default)]
    pub unarmed_allowed: bool,
    #[serde(default)]
    pub melee_allowed: bool,
    #[serde(default = "allowed")]
    pub unarmed_weapons_allowed: bool,
    #[serde(default)]
    pub wall_adjacent: bool,
    #[serde(default)]
    pub req_buffs: Vec<String>,
    #[serde(skip_deserializing)]
    pub melee: u8,
    #[serde(skip_deserializing)]
    pub unarmed: u8,
    #[serde(default)]
    pub buff_duration: u16,
    #[serde(default = "one")]
    pub max_stacks: u8,
    #[serde(default)]
    pub bonus_dodges: i16,
    #[serde(default)]
    pub bonus_blocks: i16,
    #[serde(default)]
    pub throw_immune: bool,
    #[serde(default)]
    pub quiet: bool,
    #[serde(default)]
    pub stealthy: bool,
    #[serde(skip_deserializing)]
    pub bonuses: Vec<Bonus>,
}
fn one() -> u8 {
    1
}
fn allowed() -> bool {
    true
}

impl Buff {
    fn read(row: &Value, event: BuffEvent) -> Result<Option<Self>> {
        let mut buff: Self = serde_json::from_value(row.clone())?;
        ensure!(
            !buff.id.is_empty() && buff.max_stacks > 0,
            "invalid martial art buff"
        );
        let raw_name = &row["name"];
        buff.name = raw_name
            .as_str()
            .or_else(|| raw_name["str"].as_str())
            .or_else(|| raw_name["str_sp"].as_str())
            .unwrap_or(&buff.id)
            .to_owned();
        buff.name_context = raw_name["ctxt"].as_str().map(str::to_owned);
        buff.event = event;
        if event != BuffEvent::Static && buff.buff_duration == 0 {
            return Ok(None);
        }
        for req in row["skill_requirements"].as_array().into_iter().flatten() {
            let level = u8::try_from(req["level"].as_u64().context("invalid martial skill")?)?;
            match req["name"].as_str() {
                Some("unarmed") => buff.unarmed = level,
                Some("melee") => buff.melee = level,
                _ => return Ok(None),
            }
        }
        for (key, multiply) in [("flat_bonuses", false), ("mult_bonuses", true)] {
            for bonus in row[key].as_array().into_iter().flatten() {
                let damage = || serde_json::from_value(bonus["type"].clone());
                let stat = match bonus["stat"].as_str() {
                    Some("hit") => BuffStat::Hit,
                    Some("dodge") => BuffStat::Dodge,
                    Some("block") => BuffStat::Block,
                    Some("speed") => BuffStat::Speed,
                    Some("movecost") => BuffStat::Cost,
                    Some("damage") => BuffStat::Damage(damage()?),
                    Some("arpen") => BuffStat::Penetration(damage()?),
                    Some("armor") => BuffStat::Armor(damage()?),
                    _ => continue,
                };
                if multiply && !matches!(stat, BuffStat::Damage(_) | BuffStat::Cost) {
                    continue;
                }
                let scaling = match bonus["scaling-stat"].as_str() {
                    Some("str") => Scaling::Strength,
                    Some("dex") => Scaling::Dexterity,
                    Some("int") => Scaling::Intelligence,
                    Some("per") => Scaling::Perception,
                    None => Scaling::Flat,
                    _ => continue,
                };
                let scale =
                    (bonus["scale"].as_f64().context("missing martial scale")? * 100.).round();
                ensure!(
                    (f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&scale),
                    "invalid martial scale"
                );
                buff.bonuses.push(Bonus {
                    stat,
                    scale: scale as i16,
                    scaling,
                    multiply,
                });
            }
        }
        Ok(Some(buff))
    }
}
impl MartialStyle {
    pub(super) fn read_buffs(&mut self, row: &Value) -> Result<()> {
        use BuffEvent::*;
        let mut ids = BTreeSet::new();
        for (key, event) in [
            ("static_buffs", Static),
            ("onmove_buffs", Move),
            ("onpause_buffs", Pause),
            ("onattack_buffs", Attack),
            ("onhit_buffs", Hit),
            ("onmiss_buffs", Miss),
            ("oncrit_buffs", Critical),
            ("onkill_buffs", Kill),
            ("ondodge_buffs", Dodge),
            ("onblock_buffs", Block),
            ("ongethit_buffs", GetHit),
        ] {
            for row in row[key].as_array().into_iter().flatten() {
                if let Some(buff) = Buff::read(row, event)? {
                    ensure!(
                        ids.insert(buff.id.clone()),
                        "duplicate style buff {}",
                        buff.id
                    );
                    self.buffs.push(buff);
                }
            }
        }
        Ok(())
    }
    pub fn buff_ids(&self) -> impl Iterator<Item = &str> {
        self.buffs.iter().map(|b| b.id.as_str())
    }
}
