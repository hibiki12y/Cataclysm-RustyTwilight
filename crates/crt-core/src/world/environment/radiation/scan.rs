//! Use the first charged, compatible cell in physical id order. A rejected
//! reading cannot consume either power or time.
use super::{ensure, Context, Deserialize, Point, Radiation, Result, Serialize, World};
use crate::MOVES_PER_TURN;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scan {
    Ground,
    Body,
    Implant,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RadiationReading {
    pub scan: Scan,
    pub at: u64,
    pub zone: String,
    pub position: Point,
    pub level: u32,
    pub items: Option<u32>,
    pub meter: Option<u64>,
    pub cell: Option<u64>,
    pub spent: u32,
}

impl RadiationReading {
    pub(super) fn check(&self, w: &World, r: &Radiation) -> Result<()> {
        let map = w.zone_map(&self.zone).context("unknown scan zone")?;
        let ground = r
            .background(&self.zone, map, self.position)
            .context("scan outside map")?;
        ensure!(
            self.at <= w.elapsed_moves()
                && (self.scan == Scan::Body) == self.items.is_some()
                && match self.scan {
                    Scan::Ground => self.level <= ground,
                    _ => self.level <= u32::from(u16::MAX),
                },
            "invalid radiation reading"
        );
        match (self.scan, self.meter, self.cell) {
            (Scan::Implant, None, None) => {
                ensure!(
                    w.map
                        .catalog()
                        .bionic("bio_geiger")
                        .is_some_and(|b| b.activation_j == self.spent),
                    "invalid dosimeter"
                );
            }
            (Scan::Ground | Scan::Body, Some(meter), Some(cell)) => {
                let valid = |id| id > 0 && id <= w.items.last_id;
                ensure!(
                    self.at < w.elapsed_moves()
                        && meter != cell
                        && valid(meter)
                        && valid(cell)
                        && w.map
                            .catalog()
                            .item_ids()
                            .filter_map(|id| w.map.catalog().item_definition(id))
                            .any(|d| d.use_actions.contains("GEIGER")
                                && d.charges_per_use == self.spent),
                    "invalid Geiger counter"
                );
            }
            _ => anyhow::bail!("invalid radiation sensor"),
        }
        Ok(())
    }
}

impl World<'_> {
    fn meter(&self) -> Option<(u64, u64, u32)> {
        self.items
            .batches()
            .filter(|(_, b)| b.position.is_none())
            .find_map(|(meter, b)| {
                let def = self.item_definition(b.kind)?;
                if !def.use_actions.contains("GEIGER") || def.charges_per_use == 0 {
                    return None;
                }
                self.items.batches().find_map(|(cell, c)| {
                    (c.position.is_none()
                        && def.tool_cells.contains(self.item_id(c.kind))
                        && self
                            .battery(cell)
                            .is_some_and(|s| s.charges >= def.charges_per_use))
                    .then_some((meter, cell, def.charges_per_use))
                })
            })
    }
    /// Show the actual cost before activation. Handheld costs are battery
    /// charges. The implanted dosimeter draws directly from the joule reserve.
    pub fn scan_cost(&self, scan: Scan) -> Option<u32> {
        if !self.radiation_enabled()
            || self.hp == 0
            || self.boarded_vehicle().is_some_and(|v| v.speed != 0)
        {
            return None;
        }
        if scan == Scan::Implant {
            let b = self.map.catalog().bionic("bio_geiger")?;
            return (self.has_bionic(&b.id) && self.bionic_power_j() >= u64::from(b.activation_j))
                .then_some(b.activation_j);
        }
        self.meter().map(|(_, _, n)| n)
    }
    pub fn radiation_reading(&self) -> Option<&RadiationReading> {
        self.environment.as_ref()?.radiation.as_ref()?.last.as_ref()
    }
    /// Read the pre-action dose. Like BN, the handheld scan costs 100
    /// moves, while triggering the installed dosimeter only consumes energy.
    pub fn scan_radiation(&mut self, scan: Scan) -> Result<&RadiationReading> {
        let spent = self
            .scan_cost(scan)
            .context("radiation sensor or power unavailable")?;
        let (meter, cell) = if scan == Scan::Implant {
            self.change_implant_power(-i64::from(spent));
            (None, None)
        } else {
            let (meter, cell, _) = self.meter().context("missing Geiger counter")?;
            self.change_battery(cell, spent, false)
                .map_err(|_| anyhow::anyhow!("empty Geiger counter"))?;
            (Some(meter), Some(cell))
        };
        let reading = RadiationReading {
            scan,
            at: self.elapsed_moves(),
            zone: self.active_zone().into(),
            position: self.player,
            level: match scan {
                Scan::Ground => self.radiation_at(self.player).expect("checked"),
                _ => u32::from(self.exposure().expect("enabled").radiation),
            },
            items: (scan == Scan::Body).then(|| self.item_radiation()),
            meter,
            cell,
            spent,
        };
        self.environment
            .as_mut()
            .expect("enabled")
            .radiation
            .as_mut()
            .expect("checked")
            .last = Some(reading);
        if scan != Scan::Implant {
            self.reset_aim();
            self.advance_time(self.elapsed_cost(MOVES_PER_TURN))?;
        }
        Ok(self.radiation_reading().expect("just scanned"))
    }
}
