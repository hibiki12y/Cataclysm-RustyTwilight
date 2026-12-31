//! Import non-fuel internal contents of BN vehicle parts (`b-vehicle-contents`):
//! reactors store their fuel directly in `VehiclePart::fuel` / `charges`,
//! turrets and other parts preserve `(id, charges)` in `VehiclePart::contents`,
//! also the rounds inside a belt or magazine of a turret,
//! and unsupported non-turret contents emit a warning.
use super::{children, count, valid_id, Inventory};
use crate::vehicles::{PartContent, PartDefinition, VehiclePart};
use anyhow::{ensure, Context, Result};
use serde_json::Value;

pub(super) fn read(
    part: &mut VehiclePart,
    def: &PartDefinition,
    base: &Value,
    contents: &[Value],
    inv: &mut Inventory<'_>,
) -> Result<()> {
    // BN keeps the fuel of a reactor as charges of the reactor itself, and
    // only names it in curammo.
    let reactor = def.flags.contains("REACTOR");
    let own = if reactor && !base["curammo"].is_null() {
        count(base)?.unwrap_or(0)
    } else {
        0
    };
    if contents.is_empty() && own == 0 {
        return Ok(());
    }
    if !inv.vehicle_contents_enabled {
        inv.warnings
            .insert("Non-fuel internal vehicle part contents omitted.".into());
        return Ok(());
    }
    if own > 0 {
        let id = base["curammo"]
            .as_str()
            .context("invalid BN reactor fuel id")?;
        ensure!(valid_id(id), "invalid BN reactor fuel id");
        part.fuel = Some(id.to_owned());
        part.charges = own;
    } else if reactor && contents.len() == 1 {
        let fuel = &contents[0];
        let id = fuel["typeid"]
            .as_str()
            .context("missing BN reactor fuel id")?;
        ensure!(valid_id(id), "invalid BN reactor fuel id");
        let charges = inv.child_charges(fuel, u32::MAX)?;
        if charges > 0 {
            part.fuel = Some(id.to_owned());
            part.charges = charges;
        }
        return Ok(());
    }
    if inv.flight_enabled && contents.len() == 1 {
        let fuel = &contents[0];
        if let Some(id) = fuel["typeid"].as_str() {
            let data = inv.data.vehicle_catalog()?;
            let cap = crate::world::vehicles::bunker_capacity(inv.data, data, def, id);
            if cap > 0 {
                ensure!(valid_id(id), "invalid BN bunker fuel id");
                let charges = inv.child_charges(fuel, cap)?;
                if part.hp > 0 && charges > 0 {
                    part.fuel = Some(id.to_owned());
                    part.charges = charges;
                }
                return Ok(());
            }
        }
    }
    let is_turret = def.flags.contains("TURRET");
    let mut unsupported = false;
    let mut rows: Vec<&Value> = contents.iter().rev().collect();
    while let Some(item) = rows.pop() {
        let id = item["typeid"]
            .as_str()
            .context("missing BN vehicle part content id")?;
        ensure!(valid_id(id), "invalid BN vehicle part content id");
        if is_turret {
            rows.extend(children(item)?.iter().rev());
        }
        let charges = inv.child_charges(item, u32::MAX)?;
        if charges == 0 {
            continue;
        }
        part.contents.push(PartContent {
            id: id.to_owned(),
            charges,
        });
        if !is_turret {
            unsupported = true;
        }
    }
    if unsupported {
        inv.warnings.insert(
            "Unsupported internal vehicle part contents preserved without behavior.".into(),
        );
    }
    Ok(())
}
