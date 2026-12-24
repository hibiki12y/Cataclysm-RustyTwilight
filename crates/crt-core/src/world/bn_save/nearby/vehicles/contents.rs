//! Import non-fuel internal contents of BN vehicle parts (`b-vehicle-contents`):
//! reactors store their fuel directly in `VehiclePart::fuel` / `charges`,
//! turrets and other parts preserve `(id, charges)` in `VehiclePart::contents`,
//! and unsupported non-turret contents emit a warning.
use super::{valid_id, Inventory};
use crate::vehicles::{PartContent, PartDefinition, VehiclePart};
use anyhow::{ensure, Context, Result};
use serde_json::Value;

pub(super) fn read(
    part: &mut VehiclePart,
    def: &PartDefinition,
    contents: &[Value],
    inv: &mut Inventory<'_>,
) -> Result<()> {
    if contents.is_empty() {
        return Ok(());
    }
    if !inv.vehicle_contents_enabled {
        inv.warnings
            .insert("Non-fuel internal vehicle part contents omitted.".into());
        return Ok(());
    }
    if def.flags.contains("REACTOR") && contents.len() == 1 {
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
    let is_turret = def.flags.contains("TURRET");
    let mut unsupported = false;
    for item in contents {
        let id = item["typeid"]
            .as_str()
            .context("missing BN vehicle part content id")?;
        ensure!(valid_id(id), "invalid BN vehicle part content id");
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
