//! Book lessons, repair actors and the reverse requirements of an item.
use super::{Component, Consumption, Quality, Recipe, RecipeCatalog, Requirements};
use crate::{catalog::duration, ItemDefinition, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemWork {
    Dismantle,
    Repair,
    Study,
    Maintain(super::GunMaintenance),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkReport {
    pub action: ItemWork,
    pub item: u64,
    pub kind: String,
    pub moves: u32,
    pub produced: Vec<u64>,
    pub consumption: Consumption,
    pub completed: bool,
    pub skill: Option<String>,
    pub practice: u32,
    pub learned: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repair: Option<RepairResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<Recovery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining: Option<u32>,
    /// What taking the item apart taught about its recipe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lesson: Option<super::Lesson>,
    /// A firearm repair by a kit, which has no `repair` chance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gun_repair: Option<super::GunRepairResult>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub struct Chapter {
    pub skill: Option<String>,
    pub martial_art: Option<String>,
    pub required: u8,
    pub max_level: u8,
    pub intelligence: u8,
    pub moves: u32,
    /// How much joy it gives. Not a part of the fingerprint of the rules, so
    /// that older saves still open.
    #[serde(skip)]
    pub fun: i32,
    /// Number of readable chapters before fun halves (`src/item.cpp:8113`).
    #[serde(skip)]
    pub chapters: u32,
}

impl Chapter {
    pub(super) fn read(row: &Value) -> Result<Option<Self>> {
        let Some(time) = row.get("time") else {
            return Ok(None);
        };
        let seconds = time
            .as_u64()
            .and_then(|n| n.checked_mul(60))
            .or_else(|| duration(time).and_then(|s| u64::try_from(s).ok()))
            .context("invalid book chapter duration")?;
        let moves = u32::try_from(seconds)?
            .checked_mul(MOVES_PER_TURN)
            .context("chapter duration overflow")?;
        if moves == 0 {
            return Ok(None);
        }
        Ok(Some(Self {
            skill: row["skill"]
                .as_str()
                .filter(|s| *s != "none")
                .map(str::to_owned),
            martial_art: row["martial_art"].as_str().map(str::to_owned),
            required: u8::try_from(row["required_level"].as_u64().unwrap_or(0))?,
            max_level: u8::try_from(row["max_level"].as_u64().unwrap_or(0))?,
            intelligence: u8::try_from(row["intelligence"].as_u64().unwrap_or(0))?,
            moves,
            fun: i32::try_from(row["fun"].as_i64().unwrap_or(0))?,
            chapters: u32::try_from(row["chapters"].as_u64().unwrap_or(0))?,
        }))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepairOutcome {
    Repaired,
    Refitted,
    Downsized,
    Upsized,
    Reinforced,
    Unchanged,
    Damaged,
    Destroyed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Adjustment {
    Refit,
    Downsize,
    Upsize,
    Reinforce,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TailoringPreview {
    pub action: Adjustment,
    pub moves: u32,
    pub charges: u32,
    pub encumbrance: u16,
    pub after: u16,
}

/// A repair actor sets or removes UNDERSIZE. Permanent clothing mods
/// survive a change of body size without turning into an adjustable seam.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GarmentSize {
    Undersize,
    Oversize,
    ResizedSmall,
    ResizedLarge,
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alterations {
    pub fitted: bool,
    pub reinforced: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<GarmentSize>,
}

/// Chances in hundredths of one percent, before spending any resources.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepairChance {
    pub tool: String,
    pub material: String,
    pub needed: u32,
    pub success: u16,
    pub damage: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tailoring: Option<TailoringPreview>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepairResult {
    pub chance: RepairChance,
    pub outcome: RepairOutcome,
    pub before: u32,
    pub after: Option<u32>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recovery {
    pub from_craft: bool,
    pub lost_to_skill: u32,
    pub lost_to_damage: u32,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Repair {
    materials: BTreeSet<String>,
    pub skill: String,
    pub moves: u32,
    charges: i32,
    scaling: f64,
    pub quality: i16,
    pub trains_to: u8,
}

impl Repair {
    pub(super) fn read(actor: &Value, tool: &Value) -> Result<Self> {
        let result = Self {
            materials: serde_json::from_value(actor["materials"].clone())?,
            skill: actor["skill"]
                .as_str()
                .context("missing repair skill")?
                .to_owned(),
            moves: u32::try_from(actor["move_cost"].as_u64().unwrap_or(500))?,
            quality: i16::try_from(actor["tool_quality"].as_i64().unwrap_or(0))?,
            trains_to: u8::try_from(actor["trains_skill_to"].as_u64().unwrap_or(5))?,
            charges: i32::try_from(tool["charges_per_use"].as_i64().unwrap_or(0))?,
            scaling: actor["cost_scaling"].as_f64().unwrap_or(1.0),
        };
        ensure!(
            result.moves > 0 && result.charges >= 0 && result.scaling >= 0.0,
            "invalid repair actor"
        );
        Ok(result)
    }
}

pub(crate) struct RepairChoice<'a> {
    pub actor: &'a Repair,
    pub tool: &'a str,
    pub needs: Requirements,
    pub amount: f32,
}

impl RecipeCatalog {
    /// The item that mends `material`.
    pub(crate) fn repair_part(&self, material: &str) -> Option<&str> {
        self.repair_parts.get(material).map(String::as_str)
    }

    /// Whether a repair with this tool can take this many moves.
    pub(crate) fn repair_takes(&self, tool: &str, moves: u32) -> bool {
        let actors = self.tools.repairs.get(tool);
        actors.is_some_and(|actors| actors.iter().any(|a| a.moves == moves))
    }

    /// The original item override wins over the easiest recipe. Only when
    /// neither exists does BN consult the repairs_like item.
    pub fn repair_base<'a>(&'a self, id: &'a str) -> &'a str {
        if self.tools.repair_difficulty.contains_key(id) || self.for_result(id).next().is_some() {
            id
        } else {
            self.tools.repairs_like.get(id).map_or(id, String::as_str)
        }
    }
    pub(crate) fn repair_level(&self, id: &str) -> Option<u8> {
        self.tools.repair_difficulty.get(id).copied()
    }

    pub fn chapter(&self, id: &str) -> Option<&Chapter> {
        self.tools.books.get(id)
    }
    pub fn disassembly(&self, id: &str) -> Option<&Recipe> {
        self.dismantle.get(id)
    }
    /// BN creates a paper recipe for each otherwise unhandled book,
    /// including books without a training chapter.
    pub fn paper_pages(&self, def: &ItemDefinition) -> Option<u32> {
        if !self.tools.book_ids.contains(&def.id)
            || self.disassembly(&def.id).is_some()
            || self.requirements("uncraft_book").is_none()
        {
            return None;
        }
        u32::try_from(def.volume_ml.saturating_mul(2) / 25)
            .ok()
            .map(|n| n.max(1))
    }

    pub fn disassembly_count(&self) -> usize {
        self.dismantle.len()
    }
    /// BN lists every compatible repair tool, even if the survivor has
    /// none at hand. Only a non-primitive firearm requires a gunsmith's kit.
    pub fn repair_options(&self, def: &ItemDefinition) -> (Vec<&str>, bool) {
        if def.flags.contains("NO_REPAIR") {
            return (Vec::new(), false);
        }
        let tools = if def.kind == "GUN" && !def.flags.contains("PRIMITIVE_RANGED_WEAPON") {
            self.gun_kits().map(|(id, _)| id).collect()
        } else {
            self.tools
                .repairs
                .iter()
                .filter_map(|(id, actors)| {
                    actors
                        .iter()
                        .any(|actor| !def.materials.is_disjoint(&actor.materials))
                        .then_some(id.as_str())
                })
                .collect()
        };
        (tools, def.reinforceable)
    }

    pub fn repair_tool_count(&self) -> usize {
        self.tools.repairs.len()
    }
    pub fn book_count(&self) -> usize {
        self.tools.books.len()
    }

    pub(crate) fn repairs(&self, def: &ItemDefinition, strict: bool) -> Vec<RepairChoice<'_>> {
        let mut choices = Vec::new();
        for (tool, actors) in &self.tools.repairs {
            if def.id == *tool {
                continue;
            }
            for actor in actors {
                if strict
                    && actor
                        .materials
                        .iter()
                        .any(|m| self.repair_parts.get(m) == Some(&def.id))
                {
                    continue;
                }
                // BN divides the two integer volume quantities before
                // applying its floating-point cost scaling.
                let amount = (def.volume_ml / 250) as f32 * actor.scaling as f32;
                let cost = if strict {
                    amount.ceil().max(1.0) as i32
                } else {
                    ((def.volume_ml as f64 / 250.0) * actor.scaling)
                        .ceil()
                        .max(1.0) as i32
                };
                let parts: Vec<_> = def
                    .materials
                    .intersection(&actor.materials)
                    .filter_map(|material| self.repair_parts.get(material))
                    .filter(|id| **id != def.id)
                    .map(|id| Component {
                        id: id.clone(),
                        count: cost,
                        recoverable: false,
                    })
                    .collect();
                if parts.is_empty() {
                    continue;
                }
                let count = if actor.charges == 0 {
                    -1
                } else {
                    actor.charges
                };
                let requirements = Requirements {
                    components: vec![parts],
                    tools: vec![vec![Component {
                        id: tool.clone(),
                        count,
                        recoverable: true,
                    }]],
                    qualities: vec![],
                };
                choices.push(RepairChoice {
                    actor,
                    tool,
                    needs: requirements,
                    amount,
                });
            }
        }
        choices.sort_by_key(|c| c.actor.moves);
        choices
    }
}

impl Requirements {
    /// BN replaces entire tool groups on disassembly. Inputs are now
    /// products, so only the revised tools and qualities are checked.
    pub fn reverse_tools(&self) -> Self {
        let mut tools = Vec::new();
        let mut qualities = Vec::new();
        let mut replacements = std::collections::BTreeMap::new();
        let mut press = None;
        for group in &self.tools {
            let mut replaced = false;
            for part in group {
                match part.id.as_str() {
                    "welder" | "welder_crude" | "oxy_torch" | "forge" | "char_forge" => {
                        replacements.insert("SAW_M_FINE", 1);
                    }
                    "sewing_kit" | "mold_plastic" => {
                        replacements.insert("CUT", 1);
                    }
                    "crucible" => {}
                    "press_workbench" => press = Some(("PULL", 2)),
                    "press_dowel" => press = Some(("CUT", 1)),
                    "press" => press = Some(("PULL", 1)),
                    "fire" if press.is_some() => {}
                    _ => continue,
                };
                replaced = true;
                break;
            }
            if !replaced {
                tools.push(group.clone());
            }
        }
        if let Some((id, level)) = press {
            replacements.insert(id, level);
        }
        for group in &self.qualities {
            if let Some(q) = group.iter().find(|q| q.id == "SEW") {
                let level = replacements.entry("CUT").or_insert(1);
                *level = (*level).max(q.level);
            } else if !group
                .iter()
                .any(|q| matches!(q.id.as_str(), "GLARE" | "KNIT"))
            {
                qualities.push(group.clone());
            }
        }
        for (id, level) in replacements {
            qualities.push(vec![Quality {
                id: id.to_owned(),
                level,
                amount: 1,
            }]);
        }
        Self {
            tools,
            qualities,
            components: vec![],
        }
    }
}
