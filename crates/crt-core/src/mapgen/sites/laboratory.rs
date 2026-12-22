//! Original BN laboratory access columns, cropped to the connected rooms
//! visited on a field job. The OMT offsets pair stairs and lift landings.
use super::super::spawn::Range;
use super::{Plan, SiteCatalog, SiteFloor};
use crate::{random::Random, Catalog, GeneratedMap, MapLibrary, Point, SpawnKind};
use anyhow::{ensure, Context, Result};
use serde_json::Value;

/// The lowest training room has impact damage and shells scattered in a
/// rectangle that also covers solid walls. Retain the rolled items inside
/// that rectangle, avoiding failed placements buried in the wall.
pub(in crate::mapgen) fn training_floor(
    g: &mut GeneratedMap<'_>,
    body: &Value,
    seed: u64,
) -> Result<()> {
    let mut rng = Random(seed ^ 0x6261_7368);
    let bash = &body["set"][0];
    ensure!(
        bash["point"] == "bash" && body["set"].as_array().is_some_and(|a| a.len() == 1),
        "unexpected training room damage"
    );
    let range = |v: &Value, key: &str| -> Result<Range> {
        let axis: Range = serde_json::from_value(v[key].clone())?;
        axis.check_axis(key, 24)?;
        Ok(axis)
    };
    let x = range(bash, "x")?;
    let y = range(bash, "y")?;
    let repeat: Range = serde_json::from_value(bash["repeat"].clone())?;
    let data = g.map.catalog();
    for _ in 0..repeat.pick(&mut rng) {
        let p = Point {
            x: x.pick(&mut rng),
            y: y.pick(&mut rng),
        };
        let mut cell = g.map.at(p).context("invalid impact")?;
        let Some(bash) = cell.furniture.unwrap_or(cell.terrain).site.bash.as_ref() else {
            continue;
        };
        if cell.furniture.is_some() {
            cell.furniture = bash.furniture.as_deref().and_then(|id| data.furniture(id));
        } else if let Some(terrain) = bash
            .terrain
            .as_deref()
            .and_then(|id| data.terrain(id))
            .filter(|t| t.id != "t_null")
        {
            cell.terrain = terrain;
        }
        g.map.rebuild_tile(p, cell);
    }
    let shells = &body["place_items"][0];
    ensure!(shells["item"] == "ammo_casings", "missing casing spread");
    let (left, right) = range(shells, "x")?.bounds();
    let (top, bottom) = range(shells, "y")?.bounds();
    let open = |p| g.map.standing_cost(p).is_some();
    let floor = (top..=bottom)
        .flat_map(|y| (left..=right).map(move |x| Point { x, y }))
        .filter(|&p| open(p))
        .collect::<Vec<_>>();
    ensure!(!floor.is_empty(), "no training room floor");
    for item in &mut g.spawns {
        if item.kind == SpawnKind::Item && item.id.ends_with("_casing") && !open(item.position) {
            item.position = floor[rng.below(floor.len() as u64) as usize];
        }
    }
    Ok(())
}

impl SiteCatalog {
    pub(crate) fn laboratory_floor<'a>(
        &self,
        data: &'a Catalog,
        maps: &MapLibrary,
        step: &crate::community::MissionDefinition,
        z: i8,
        seed: u64,
    ) -> Result<SiteFloor<'a>> {
        let micro = step.encounter() == Some(crate::community::Encounter::Microlab);
        let (id, from, to, y) = match (micro, z) {
            (true, 0) => ("4x4_microlab_surface", 2, 2, 1),
            (true, -2) => ("4x4_microlab_surface", 1, 2, 1),
            (false, 0) => ("lab_mutagen_6_level", -3, -1, 0),
            (false, -3..=-1) => ("lab_mutagen_6_level", -1, -1, 0),
            (false, -5..=-4) => ("lab_mutagen_6_level", -1, 1, 0),
            _ => anyhow::bail!("unsupported laboratory floor"),
        };
        let source = self
            .plans
            .get(id)
            .and_then(|p| p.get(&z))
            .context("missing laboratory floor")?;
        ensure!(!source.duplicate, "ambiguous laboratory floor");
        let mut plan = Plan {
            rooms: step.lab_rooms(),
            ..Plan::default()
        };
        for x in from..=to {
            let p = source
                .cells
                .get(&(x, y))
                .context("missing laboratory room")?;
            plan.cells.insert((x, y), p.clone());
        }
        plan.assemble(data, maps, id, z, seed)
    }
}

impl SiteFloor<'_> {
    pub(crate) fn holdout(
        &mut self,
        maps: &MapLibrary,
        updates: &[Value],
        seed: u64,
    ) -> Result<()> {
        let [update] = updates else {
            anyhow::bail!("missing logistics update")
        };
        let station = self
            .sections
            .iter()
            .find(|s| s.map == "underground_lab_cargo_stationA_sub_station")
            .context("no logistics station")?;
        let mut body = update.clone();
        let data = self.generated.map.catalog();
        let ownership = &body["faction_owner"][0];
        ensure!(ownership["id"] == "tcl_holdouts", "invalid holdout faction");
        let [left, right]: [u16; 2] = serde_json::from_value(ownership["x"].clone())?;
        let [top, bottom]: [u16; 2] = serde_json::from_value(ownership["y"].clone())?;
        let local = |x, y| {
            station
                .translate(Point { x, y })
                .context("invalid holdout coordinate")
        };
        self.generated.map.territory = Some((
            "tcl_holdouts".into(),
            local(left, top)?,
            local(right, bottom)?,
        ));
        // The safe names a concrete item in its group slot. Resolve the id
        // explicitly instead of rolling a nonexistent item group.
        let files = body["mapping"]["S"]["items"].take();
        ensure!(
            files[0]["item"] == "classified_file_docmission" && files[0]["chance"] == 100,
            "missing classified file"
        );
        body["mapping"]["S"] = serde_json::json!({"item":files});
        body["fill_ter"] = Value::from("t_floor");
        let mut change = maps
            .projected_template(data, body, seed)
            .context("invalid logistics update")?;
        for p in super::paint::points((24, 24)) {
            let source = change.map.at(p).context("incomplete holdout")?;
            let point = local(p.x, p.y)?;
            let mut cell = self.generated.map.at(point).context("invalid station")?;
            if source.terrain.id != "t_floor" {
                cell.terrain = source.terrain;
            }
            if source.furniture.is_some() {
                cell.furniture = source.furniture;
            }
            self.generated.map.rebuild_tile(point, cell);
        }
        super::nested::rotate_section(&mut change, station.turns)?;
        self.generated.map.initial_traps.extend(
            change
                .map
                .initial_traps
                .into_iter()
                .map(|trap| trap.offset(station.origin)),
        );
        self.generated
            .map
            .annotate(station.origin, change.map.annotations);
        for mut spawn in change.spawns {
            spawn.position.x += station.origin.x;
            spawn.position.y += station.origin.y;
            self.generated.spawns.push(spawn);
        }
        Ok(())
    }
}
