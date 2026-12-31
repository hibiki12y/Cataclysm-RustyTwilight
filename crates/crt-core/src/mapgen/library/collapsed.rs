//! The collapsed tower has two complete sibling grids. Keep them out of
//! the ordinary start index and roll the whole floor before its mission update.
use super::{nested, Catalog, GeneratedMap, MapLibrary, Point, Random};
use crate::{
    mapgen::{spawn::Range, SiteFloor, SiteSection, Spawn, SpawnKind},
    overmap::Vertical,
    Map,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Impact {
    point: String,
    x: Range,
    y: Range,
    repeat: Range,
}

fn damage(map: &mut Map<'_>, at: Point, debris_rng: Option<&mut Random>, spawns: &mut Vec<Spawn>) {
    // The last BN rectangle extends three columns beyond the actual grid.
    let Some(mut cell) = map.at(at) else { return };
    if Vertical::Down.available(cell) || Vertical::Up.available(cell) {
        return;
    }
    let Some(bash) = cell.furniture.unwrap_or(cell.terrain).site.bash.as_ref() else {
        return;
    };
    let dropped: Vec<(String, u32)> = match debris_rng {
        Some(rng) => bash
            .debris
            .iter()
            .filter_map(|d| {
                if rng.below(100) >= u64::from(d.probability) {
                    return None;
                }
                let count = d.min + rng.below(1 + u64::from(d.max - d.min)) as u16;
                (count > 0
                    && map.catalog().item_kind(&d.item).is_some()
                    && map.catalog().spawn_enabled(SpawnKind::Item, &d.item))
                .then(|| (d.item.clone(), u32::from(count)))
            })
            .collect(),
        None => Vec::new(),
    };
    if cell.furniture.is_some() {
        cell.furniture = bash
            .furniture
            .as_deref()
            .and_then(|id| map.catalog().furniture(id));
    } else if let Some(terrain) = bash
        .terrain
        .as_deref()
        .filter(|&t| t != "t_null")
        .and_then(|id| map.catalog().terrain(id))
    {
        cell.terrain = terrain;
    }
    // A collapse must not turn a usable doorway or floor into a dead end.
    if !map.can_walk_or_open(at) || cell.move_cost().is_some() && map.supported(cell) {
        map.rebuild_tile(at, cell);
        for (id, count) in dropped {
            spawns.push(Spawn::new(SpawnKind::Item, id, at, count));
        }
    }
}

impl MapLibrary {
    /// Draw the actual damaged grid before cropping the requested section.
    /// A newly visited basement has no mission photonics cache yet.
    pub(in crate::mapgen) fn scenario_tower<'a>(
        &self,
        data: &'a Catalog,
        id: &str,
        seed: u64,
        turns: u16,
    ) -> Result<Option<GeneratedMap<'a>>> {
        let Some((&z, _)) = self
            .collapsed
            .iter()
            .find(|(_, (grid, _))| grid.ids().any(|name| name == id))
        else {
            return Ok(None);
        };
        let mut floor = self.draw_tower(data, z, None, seed, true)?;
        let section = floor
            .sections
            .iter()
            .find(|s| s.map == id)
            .context("missing tower section")?;
        Self::crop(&mut floor.generated, section.origin)?;
        nested::rotate_section(&mut floor.generated, turns)?;
        Ok(Some(floor.generated))
    }

    pub(in crate::mapgen) fn tower_floor<'a>(
        &self,
        data: &'a Catalog,
        z: i8,
        updates: &[Value],
        seed: u64,
        with_debris: bool,
    ) -> Result<SiteFloor<'a>> {
        self.draw_tower(data, z, (z == -1).then_some(updates), seed, with_debris)
    }

    fn draw_tower<'a>(
        &self,
        data: &'a Catalog,
        z: i8,
        mission: Option<&[Value]>,
        seed: u64,
        with_debris: bool,
    ) -> Result<SiteFloor<'a>> {
        let (grid, mut body) = self
            .collapsed
            .get(&z)
            .cloned()
            .context("missing tower grid")?;
        let size = grid.size()?;
        ensure!(size == (72, 48), "invalid tower size");
        let rows = body.as_object_mut().context("missing tower mapgen")?;
        let impacts: Vec<Impact> =
            serde_json::from_value(rows.remove("set").context("missing tower damage")?)?;
        ensure!(impacts.len() == 6, "unexpected tower damage rectangles");
        if let Some(updates) = mission {
            let [update] = updates else {
                anyhow::bail!("missing tower update")
            };
            let nests = &update["place_nested"];
            ensure!(
                nests == &json!([{"chunks":["robofac_mi3_photonics_chunk"],"x":10,"y":22}]),
                "unexpected photonics location"
            );
            ensure!(
                rows.insert("place_nested".into(), nests.clone()).is_none(),
                "conflicting tower update"
            );
        }
        let library = &self
            .starts
            .as_ref()
            .context("start map index not loaded")?
            .nested;
        let template =
            nested::Template::read(body, Some(size), true).context("invalid tower mapgen")?;
        ensure!(
            template.size() == size && library.supports(data.into(), &template),
            "unsupported tower mapgen"
        );
        let (mut generated, turns) = library.generate(&template, data, seed)?;
        ensure!(turns == 0, "rotated tower grid");
        grid.check(size)?;
        let sections = grid
            .origins()
            .into_iter()
            .map(|(map, origin)| SiteSection {
                map,
                origin,
                turns: 0,
            })
            .collect::<Vec<_>>();
        let map = &mut generated.map;
        map.floor_sections = sections.clone().into();
        map.set_elevation(z);
        let mut rng = Random(seed ^ 0x746f_7765_725f_7631 ^ z as u64);
        let mut debris_rng = with_debris.then_some(Random(seed ^ 0x6465_6272_6973_7631 ^ z as u64));
        let mut debris = Vec::new();
        for impact in impacts {
            ensure!(
                impact.point == "bash" && impact.repeat.bounds().1 <= 576,
                "invalid tower damage"
            );
            for _ in 0..impact.repeat.pick(&mut rng) {
                let at = Point {
                    x: impact.x.pick(&mut rng),
                    y: impact.y.pick(&mut rng),
                };
                damage(map, at, debris_rng.as_mut(), &mut debris);
            }
        }
        if mission.is_some() {
            let at = Point { x: 10, y: 22 };
            let mut items = generated
                .spawns
                .iter()
                .filter(|s| s.kind == SpawnKind::Item && s.id == "template_photonics");
            ensure!(
                items
                    .next()
                    .is_some_and(|s| s.position == at && s.count == 1)
                    && items.next().is_none()
                    && data.spawn_enabled(SpawnKind::Item, "template_photonics")
                    && map.at(at).is_some_and(|c| c.terrain.id == "t_metal_floor"),
                "missing photonics template"
            );
            // If every roll missed the partition, use the concrete wall's
            // real destruction chain at the one-tile gap between corridors.
            let stairs = Point { x: 59, y: 27 };
            if !map.connected_to(stairs)(at) {
                let gap = Point { x: 31, y: 30 };
                for _ in 0..2 {
                    if map.standing_cost(gap).is_some() {
                        break;
                    }
                    damage(map, gap, debris_rng.as_mut(), &mut debris);
                }
            }
            ensure!(
                map.connected_to(stairs)(at),
                "unreachable photonics template"
            );
        }
        if with_debris {
            generated.spawns.extend(debris);
        }
        Ok(SiteFloor {
            sections,
            offset: [0, 0],
            generated,
        })
    }
}
