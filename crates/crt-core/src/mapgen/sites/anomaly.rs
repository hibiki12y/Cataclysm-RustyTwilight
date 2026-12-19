//! The physics lab has no surface entrance. Put the southbound public
//! subway platform directly north of its own underground terminus.
use super::{paint, Plan, SiteCatalog, SiteFloor};
use crate::{map::LabShift, Catalog, MapLibrary};
use anyhow::{ensure, Context, Result};
use std::sync::Arc;

impl SiteCatalog {
    pub(crate) fn physics_floor<'a>(
        &self,
        data: &'a Catalog,
        maps: &MapLibrary,
        z: i8,
        seed: u64,
    ) -> Result<SiteFloor<'a>> {
        let mut plan = Plan::default();
        if (-2..=0).contains(&z) {
            let subway = self
                .plans
                .get("sub_station")
                .and_then(|levels| levels.get(&z))
                .context("missing subway platform")?;
            ensure!(!subway.duplicate, "ambiguous subway floor");
            let room = subway.cells.get(&(0, 0)).context("missing subway room")?;
            plan.cells.insert((3, -2), room.clone());
        }
        let id = "physics_microlab";
        let span = match z {
            -2 => Some(-1..=4),
            -3 => Some(4..=4),
            -4 => Some(-3..=4),
            -6 => Some(-3..=0),
            -10 => Some(-4..=0),
            -1 | 0 => None,
            _ => anyhow::bail!("unsupported physics floor"),
        };
        if let Some(span) = span {
            let lab = self
                .plans
                .get(id)
                .and_then(|floors| floors.get(&z))
                .context("missing physics floor")?;
            ensure!(!lab.duplicate, "ambiguous physics floor");
            for y in span {
                let room = lab.cells.get(&(3, y)).context("missing physics chamber")?;
                plan.cells.insert((3, y), room.clone());
            }
        }
        let mut layer = plan.assemble(data, maps, id, z, seed)?;
        let update = match z {
            -6 => (
                "microlab_portal_elevator_physics_glass",
                "microlab_portal_elevator_physics_shift",
            ),
            -10 => (
                "microlab_nether_glass_entrance",
                "microlab_nether_glass_shift",
            ),
            _ => return Ok(layer),
        };
        let room = layer
            .sections
            .iter()
            .find(|s| s.map == update.0)
            .context("missing shifting room")?;
        let trap = format!("tr_{}", update.1);
        ensure!(
            layer
                .generated
                .map
                .initial_traps()
                .iter()
                .any(|t| t.id == trap),
            "missing shift mechanism"
        );
        let mut body = maps
            .shifts
            .get(update.1)
            .context("missing room update")?
            .clone();
        // The nested template leaves spaces untouched. Use the floor's
        // base terrain as a sentinel, never paint the blank cells.
        body["fill_ter"] = "t_strconc_floor".into();
        let overlay = maps.projected_template(data, body, seed)?;
        let mut changes = Vec::new();
        for p in paint::points((24, 24)) {
            let cell = overlay.map.at(p).context("incomplete physics update")?;
            if cell.terrain.id != "t_strconc_floor" || cell.furniture.is_some() {
                changes.push((room.translate(p).context("invalid shift coordinate")?, cell));
            }
        }
        ensure!(!changes.is_empty(), "empty physics update");
        layer.generated.map.shift = Some(Arc::new(LabShift { trap, changes }));
        Ok(layer)
    }
}
