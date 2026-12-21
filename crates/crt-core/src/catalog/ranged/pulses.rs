//! An electronic pulse and blast pressure have independent radii. Resolve
//! the transform once, after the active tool and all its parents exist.
use super::{Catalog, DamageType, ExplosionStats, Item, ItemDefinition};
use crate::fingerprint::Fingerprint;
use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Distances from the point of impact, in map squares. A zero radius still
/// reaches an electronic creature on the square itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct PulseRadii {
    pub emp: Option<u16>,
    pub scrambler: Option<u16>,
}

/// A tool with an electronic pulse and optional physical blast. The
/// fuse is measured in seconds from the throw.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct PulseTool {
    pub radii: PulseRadii,
    pub pressure: Option<ExplosionStats>,
    pub fuse: u16,
}

impl PulseTool {
    /// The fuse and outer limit travel in the existing throw journal.
    /// Damage uses the original pressure radius, never the pulse radius.
    pub(crate) fn preview(self) -> ExplosionStats {
        let stats = self.pressure.unwrap_or(ExplosionStats {
            damage: 0,
            radius: 0,
            fuse: 0,
            fragment_damage: 0,
            fragment_range: 0,
            fragment_type: DamageType::Bullet,
            fragment_armor_percent: 100,
        });
        ExplosionStats {
            radius: stats
                .radius
                .max(self.radii.emp.unwrap_or(0))
                .max(self.radii.scrambler.unwrap_or(0)),
            fuse: self.fuse,
            ..stats
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Pulses {
    tools: BTreeMap<Item, PulseTool>,
    timers: BTreeMap<Item, u32>,
    invalid: Option<String>,
    rules: OnceLock<u64>,
}

impl Pulses {
    /// Keep diagnostics local to this rule. A bad mod must not break
    /// loading an older campaign in which pulses were inert.
    pub(super) fn add(
        &mut self,
        item: Item,
        def: &ItemDefinition,
        action: &Value,
        pressure: Option<ExplosionStats>,
    ) {
        let radius = |key| -> Result<Option<u16>> {
            match action.get(key) {
                None => Ok(None),
                Some(n) if n == -1 => Ok(None),
                Some(n) => Ok(Some(u16::try_from(n.as_u64().context("invalid radius")?)?)),
            }
        };
        match (radius("emp_blast_radius"), radius("scrambler_blast_radius")) {
            (Ok(None), Ok(None)) => {}
            (Ok(emp), Ok(scrambler)) => {
                self.timers.insert(item, def.tool_capacity);
                self.tools.insert(
                    item,
                    PulseTool {
                        radii: PulseRadii { emp, scrambler },
                        pressure,
                        fuse: 0,
                    },
                );
            }
            _ => self.invalid = Some(format!("{}: invalid pulse radius", def.id)),
        }
    }

    /// A set_timer activation needs a deterministic default in a
    /// single throw action. Use the active tool's maximum charge.
    pub(super) fn link(&mut self, item: Item, active: Item, target: &str, fuse: Option<u16>) {
        let Some(&tool) = self.tools.get(&active) else {
            return;
        };
        let fuse = fuse.or_else(|| u16::try_from(*self.timers.get(&active)?).ok());
        let Some(fuse) = fuse.filter(|&n| n > 0) else {
            self.invalid = Some(format!("{target}: invalid pulse timer"));
            return;
        };
        self.tools.insert(item, PulseTool { fuse, ..tool });
    }
}

impl Catalog {
    pub fn pulse_tool(&self, item: Item) -> Option<PulseTool> {
        self.items.ranged.pulses.tools.get(&item).copied()
    }

    pub(crate) fn pulse_rules(&self) -> Result<u64> {
        let pulses = &self.items.ranged.pulses;
        if let Some(&rules) = pulses.rules.get() {
            return Ok(rules);
        }
        if let Some(reason) = &pulses.invalid {
            anyhow::bail!("{reason}");
        }
        let mut hash = Fingerprint::new();
        let tools: BTreeMap<_, _> = pulses
            .tools
            .iter()
            .map(|(&item, tool)| (self.item_id(item), tool))
            .collect();
        hash.record(&tools)?;
        for id in self.item_ids() {
            if let Some(d) = self
                .item_definition(id)
                .filter(|d| d.battery_powered && d.tool_capacity > 0)
            {
                hash.record(&(id, d.tool_capacity, d.tool_initial))?;
            }
        }
        for d in self
            .monster_definitions()
            .filter(|d| d.flags.contains("ELECTRONIC"))
        {
            hash.record(&(
                &d.id,
                d.combat.size_penalty,
                &d.revert_to_itype,
                &d.starting_ammo,
                d.flags.contains("INTERIOR_AMMO"),
                d.flags.contains("PAY_BOT"),
            ))?;
        }
        Ok(*pulses.rules.get_or_init(|| hash.finish()))
    }
}
