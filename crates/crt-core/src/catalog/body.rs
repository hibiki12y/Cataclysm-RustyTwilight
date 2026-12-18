//! Same-size melee targets and the single coverage layer used by the two valley armors.

use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

use super::{positive, string_set};

/// Human parts with a nonzero same-size weight in BN's anatomy::select_body_part.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyPart {
    Torso,
    Head,
    Eyes,
    ArmL,
    ArmR,
    LegL,
    LegR,
}

impl BodyPart {
    pub const ALL: [Self; 7] = [
        Self::Torso,
        Self::Head,
        Self::Eyes,
        Self::ArmL,
        Self::ArmR,
        Self::LegL,
        Self::LegR,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Torso => "torso",
            Self::Head => "head",
            Self::Eyes => "eyes",
            Self::ArmL => "arm_l",
            Self::ArmR => "arm_r",
            Self::LegL => "leg_l",
            Self::LegR => "leg_r",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|part| part.id() == id)
    }
}

#[derive(Default)]
pub(super) struct HitWeights([Option<u16>; BodyPart::ALL.len()]);

impl HitWeights {
    pub(super) fn add(&mut self, record: &Value) -> Result<()> {
        let id = record["id"].as_str().context("missing body_part id")?;
        let Some(part) = BodyPart::from_id(id) else {
            return Ok(());
        };
        let slot = &mut self.0[part as usize];
        ensure!(slot.is_none(), "duplicate body_part {id}");
        let sizes: [f64; 3] = serde_json::from_value(record["hit_size_relative"].clone())
            .with_context(|| format!("{id} requires three hit_size_relative weights"))?;
        // BN uses index 1 when attacker and target are the same size. Keep integer
        // hundredths so the random draw and checkpoint rules agree on every platform.
        let weight = sizes[1] * 100.0;
        ensure!(
            sizes.iter().all(|&n| n >= 0.0)
                && weight <= f64::from(u16::MAX)
                && (weight - weight.round()).abs() < 1.0e-8,
            "invalid {id} hit_size_relative weight"
        );
        *slot = Some(weight.round() as u16);
        Ok(())
    }

    pub(super) fn resolve(self) -> Result<[u16; BodyPart::ALL.len()]> {
        // Tile-only catalogs and small combat fixtures have no anatomy definitions.
        if self.0.iter().all(Option::is_none) {
            return Ok([3333, 233, 33, 2000, 2000, 1200, 1200]);
        }
        let mut weights = [0; BodyPart::ALL.len()];
        for (i, part) in BodyPart::ALL.into_iter().enumerate() {
            weights[i] = self.0[i].with_context(|| format!("missing body_part {}", part.id()))?;
        }
        ensure!(
            weights.iter().any(|&n| n != 0),
            "no positive hit_size_relative weights"
        );
        Ok(weights)
    }
}

/// A successful coverage roll on a protected part blocks up to the material thickness.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ArmorStats {
    pub protection: u16,
    pub coverage: u8,
    pub encumbrance: u16,
    parts: [bool; BodyPart::ALL.len()],
}

impl ArmorStats {
    pub fn covers(self, part: BodyPart) -> bool {
        self.parts[part as usize]
    }

    /// A single armor layer hinders movement on every part it covers, regardless of hit rolls.
    pub fn encumbrance_on(self, part: BodyPart) -> u32 {
        if self.covers(part) {
            u32::from(self.encumbrance)
        } else {
            0
        }
    }

    pub(super) fn read(record: &Value) -> Result<Self> {
        let protection = positive(record, "material_thickness")?;
        let encumbrance = match record.get("encumbrance") {
            None => 0,
            Some(value) => value
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .context("encumbrance must be an integer from 0 to 65535")?,
        };
        let (covers, coverage) = match (record.get("covers"), record.get("coverage")) {
            // Preserve legacy fixtures which supply a flat damage reduction only.
            (None, None) => {
                return Ok(Self {
                    protection,
                    coverage: 100,
                    encumbrance,
                    parts: [true; BodyPart::ALL.len()],
                })
            }
            (Some(parts), Some(percent)) => (parts, percent),
            _ => bail!("armor requires both covers and coverage"),
        };
        let coverage = coverage
            .as_u64()
            .filter(|&n| n <= 100)
            .context("coverage must be an integer from 0 to 100")? as u8;
        let names = string_set(covers).context("invalid covers")?;
        ensure!(!names.is_empty(), "empty covers");
        let mut parts = [false; BodyPart::ALL.len()];
        for name in names {
            match name.as_str() {
                "arms" => {
                    parts[BodyPart::ArmL as usize] = true;
                    parts[BodyPart::ArmR as usize] = true;
                }
                "legs" => {
                    parts[BodyPart::LegL as usize] = true;
                    parts[BodyPart::LegR as usize] = true;
                }
                _ => {
                    let part = BodyPart::from_id(&name)
                        .with_context(|| format!("unsupported covers entry {name:?}"))?;
                    parts[part as usize] = true;
                }
            }
        }
        Ok(Self {
            protection,
            coverage,
            encumbrance,
            parts,
        })
    }
}
