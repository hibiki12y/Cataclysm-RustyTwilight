//! Generate mission targets with the original inhabitants, before the first
//! entry. A saved dead actor must still occupy a slot in this blueprint.
use super::{gate, gate_near, Building, Floor, SIDES};
use crate::{
    community::{FieldSite, Goal, MissionDefinition, Objective},
    overmap::{RegionCoord, SiteCatalog},
    Catalog, Cell, Direction, Map, MapLibrary, Point, World,
};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

fn range(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

fn squares(map: &Map<'_>) -> impl Iterator<Item = Point> {
    let w = map.width();
    (0..map.height()).flat_map(move |y| (0..w).map(move |x| Point { x, y }))
}

/// A single isolated room can have a solid west wall (especially the
/// underground lab). Create the shortest access from its reachable area.
fn entrance(map: &mut Map<'_>, near: Point, east: bool) -> Result<Point> {
    let floor = squares(map)
        .filter(|&p| map.at(p).is_some_and(super::super::frontier::roads::safe))
        .min_by_key(|&p| (range(p, near), p.y, p.x))
        .context("no walkable quest terrain")?;
    let x_edge = if east { map.width() - 1 } else { 0 };
    let edge = {
        let connected = map.connected_to(floor);
        squares(map)
            .filter(|&p| {
                p.y > 0
                    && p.y + 1 < map.height()
                    && connected(p)
                    && map.at(p).is_some_and(super::super::frontier::roads::safe)
            })
            .min_by_key(|p| (p.x.abs_diff(x_edge), p.y.abs_diff(12)))
            .context("isolated mission site")?
    };
    let tile = Cell {
        terrain: map.catalog().terrain("t_floor").context("missing floor")?,
        furniture: None,
    };
    for x in x_edge.min(edge.x)..=x_edge.max(edge.x) {
        let point = Point { x, y: edge.y };
        if !map
            .at(point)
            .is_some_and(super::super::frontier::roads::safe)
        {
            map.rebuild_tile(point, tile);
        }
    }
    Ok(Point {
        x: x_edge,
        y: edge.y,
    })
}

fn place_actor(world: &mut World<'_>, at: Point, from: Point, id: &str) -> Result<usize> {
    let point = {
        let connected = world.map().connected_to(from);
        squares(world.map())
            .filter(|&p| {
                p.x > 0
                    && p.y > 0
                    && p.x + 1 < world.map().width()
                    && p.y + 1 < world.map().height()
                    && p != world.player()
                    && connected(p)
                    && world
                        .map()
                        .at(p)
                        .is_some_and(super::super::frontier::roads::safe)
                    && world.monsters().iter().all(|z| z.position != p)
            })
            .min_by_key(|&p| (range(at, p), p.y, p.x))
            .context("no reachable target tile")?
    };
    let slot = world.monsters().len();
    world.spawn_monster(point, id)?;
    Ok(slot)
}

impl<'a> Building<'a> {
    /// Keep the actual item tile, including storage such as the bakery
    /// refrigerator. Only carve access if the west wall seals that room.
    pub fn mission_item_section(
        data: &'a Catalog,
        maps: &MapLibrary,
        quest: &MissionDefinition,
        seed: u64,
    ) -> Result<Self> {
        Self::delivery_section(data, maps, quest, seed, false)
    }

    fn delivery_section(
        data: &'a Catalog,
        maps: &MapLibrary,
        quest: &MissionDefinition,
        seed: u64,
        through: bool,
    ) -> Result<Self> {
        let id = quest
            .mission_item_site()
            .context("missing item destination")?;
        let mut generated = maps.build_start(data, id, seed)?;
        let section = generated
            .map
            .section
            .clone()
            .context("missing mission footprint")?;
        let at = section
            .translate(quest.mission_item_anchor().context("missing item anchor")?)
            .context("invalid mission item location")?;
        let entry = entrance(&mut generated.map, at, false)?;
        if through {
            entrance(&mut generated.map, entry, true)?;
        }
        let initial = World::from_sector(generated, seed)?;
        let gates = {
            let connected = initial.map().connected_to(entry);
            ensure!(
                Direction::ALL
                    .into_iter()
                    .filter_map(|d| at.neighbor(d))
                    .any(&connected),
                "mission item is unreachable"
            );
            SIDES.map(|dir| gate(&initial, dir, &connected))
        };
        ensure!(gates[3].is_some(), "no western entrance to {id}");
        let ground = Floor {
            initial,
            sections: vec![section],
            offset: [0, 0],
        };
        Ok(Self {
            id: id.into(),
            seed,
            floors: BTreeMap::from([(0, ground)]),
            gates,
            encounter: None,
        })
    }

    /// A field assignment uses a real section or regional terrain. Roll the
    /// objective pack separately from ordinary spawns, retaining their slots.
    pub fn assignment(
        data: &'a Catalog,
        maps: &MapLibrary,
        sites: &SiteCatalog,
        quest: &MissionDefinition,
        seed: u64,
    ) -> Result<Self> {
        let Goal::Assignment(task) = &quest.goal else {
            anyhow::bail!("not a field assignment")
        };
        let mut generated = task.start_map(sites, data, maps, seed)?;
        let section = generated
            .map
            .section
            .clone()
            .context("missing mission footprint")?;
        let mut at = section
            .translate(task.at)
            .context("invalid mission position")?;
        let entry = entrance(&mut generated.map, at, false)?;
        entrance(&mut generated.map, entry, true)?;
        if let Objective::Terminal { action, .. } = &task.action {
            // The lab and house console is created by the mission start
            // effect. Existing radio and shelter consoles have fixed tiles.
            if action == "download_software" {
                let connected = generated.map.connected_to(entry);
                at = squares(&generated.map)
                    .filter(|&p| {
                        p.x > 1
                            && p.y > 1
                            && connected(p)
                            && generated.map.standing_cost(p).is_some()
                            && generated.spawns.iter().all(|s| s.position != p)
                    })
                    .min_by_key(|&p| (range(p, at), p.y, p.x))
                    .context("no accessible computer")?;
            }
            generated.map.rebuild_tile(
                at,
                Cell {
                    terrain: data.terrain("t_console").context("missing console")?,
                    furniture: None,
                },
            );
            ensure!(
                Direction::ALL
                    .into_iter()
                    .filter_map(|d| at.neighbor(d))
                    .any(generated.map.connected_to(entry)),
                "computer sealed off"
            );
        }
        let rolls = generated.map.mission_spawns(task, seed)?;
        let mut initial = World::from_sector(generated, seed)?;
        let mut targets = Vec::new();
        let mut names = BTreeMap::new();
        for roll in rolls {
            let spawn = roll.spawn;
            if !data.spawn_enabled(spawn.kind, &spawn.id) {
                ensure!(!roll.target, "mission target disabled by mod");
                continue;
            }
            let anchor = section
                .translate(spawn.position)
                .context("invalid mission actor position")?;
            for _ in 0..spawn.count {
                let slot = place_actor(&mut initial, anchor, entry, &spawn.id)?;
                if let Some(name) = roll.name.filter(|_| quest.mission_identities) {
                    names.insert(slot, name.to_owned());
                }
                if roll.target {
                    targets.push(slot);
                }
            }
        }
        initial.set_field_site(FieldSite {
            id: quest.id.clone(),
            at,
            targets,
            names,
            scanner: None,
        });
        let gates = {
            let connected = initial.map().connected_to(entry);
            SIDES.map(|dir| gate(&initial, dir, &connected))
        };
        ensure!(gates[3].is_some(), "no western entrance to {}", task.map);
        let sections = if initial.map().floor_sections.is_empty() {
            vec![section]
        } else {
            initial.map().floor_sections.to_vec()
        };
        let ground = Floor {
            initial,
            sections,
            offset: [0, 0],
        };
        Ok(Self {
            id: task.map.clone(),
            seed,
            floors: BTreeMap::from([(0, ground)]),
            gates,
            encounter: None,
        })
    }
}

impl<'a> Building<'a> {
    /// Follow real BN destinations in order. Only the requested section
    /// counts as explored, even for a multi-section overmap special.
    pub fn mission_route(
        data: &'a Catalog,
        maps: &MapLibrary,
        rules: &crate::community::CommunityCatalog,
        id: &str,
        seed: u64,
    ) -> Result<Vec<Self>> {
        let sites = data.site_catalog()?;
        let mut route = Vec::new();
        let through = rules.missions().values().any(|m| m.encounter().is_some());
        let mut seen = std::collections::BTreeSet::new();
        let mut current = rules.missions().get(id);
        while let Some(step) = current.filter(|q| seen.insert(&q.id)) {
            let start = route.len();
            if let Some(kind) = step.encounter() {
                use crate::community::Encounter;
                let mut area = match kind {
                    Encounter::Anomaly
                    | Encounter::Microlab
                    | Encounter::Logistics
                    | Encounter::Security => Self::laboratory(data, maps, &sites, step, seed)?,
                    Encounter::Office => Self::office_tower(data, maps, &sites, seed)?,
                    Encounter::Necropolis => {
                        let mut vault = Self::new(&sites, data, maps, "Necropolis", seed)?;
                        if !step.underground_issuer() {
                            vault.encounter = Some((
                                crate::overmap::RegionCoord::new(
                                    i32::try_from(route.len() + 1)?,
                                    0,
                                ),
                                Some(step.id.clone()),
                            ));
                        }
                        route.push(vault);
                        // Keep one instance of the captain's floor. The
                        // operator's outdoor followups use separate sites.
                        current = rules.radio_assignment();
                        continue;
                    }
                    Encounter::Photonics => Self::photonics(data, maps, &sites, step, seed)?,
                    Encounter::Hospital => Self::hospital_site(data, maps, &sites, step, seed)?,
                    Encounter::Cabin => Self::cult_cabin(data, maps, &sites, seed)?,
                    Encounter::SupplyDrop
                    | Encounter::Ranch
                    | Encounter::Convoy
                    | Encounter::Prototype
                    | Encounter::Prison
                    | Encounter::Analyzer => {
                        Self::route_section(data, maps, &sites, step, &step.route_maps()[0], seed)?
                    }
                };
                area.encounter = Some((
                    crate::overmap::RegionCoord::new(i32::try_from(route.len() + 1)?, 0),
                    Some(step.id.clone()),
                ));
                route.push(area);
                if kind == Encounter::Convoy
                    || (kind == Encounter::Photonics
                        && !route.iter().any(|site| site.id == "hub_01"))
                {
                    let mut hub =
                        Self::from_site(&sites.hub_surface()?, data, maps, "hub_01", seed, true)?;
                    if rules.hub_elevator() {
                        let region =
                            crate::overmap::RegionCoord::new(i32::try_from(route.len() + 1)?, 0);
                        hub.encounter = Some((region, None));
                        hub.add_hub_floors(&sites, data, maps)?;
                    }
                    route.push(hub);
                }
                if kind == Encounter::Ranch {
                    if let Some(region) = rules.solar_region() {
                        route.push(Self::solar_center(
                            &sites,
                            data,
                            maps,
                            seed,
                            region,
                            route.len(),
                        )?);
                    } else {
                        route.push(Self::route_section(
                            data,
                            maps,
                            &sites,
                            step,
                            "evac_center_8",
                            seed,
                        )?);
                    }
                }
            } else if let Some(region) = step.solar_destination() {
                // The prospectus route already reserved this garage.
                if route.is_empty() {
                    route.push(Self::solar_center(&sites, data, maps, seed, region, 0)?);
                } else {
                    ensure!(
                        route.last().is_some_and(|a| a.id == "evac_center_8")
                            && route.len() == usize::try_from(region.x)?,
                        "wrong center on merchant route"
                    );
                }
            } else if let Some(tower) = step.rescue_tower() {
                route.push(Self::scout_tower(&sites, data, maps, tower, seed)?);
            } else if matches!(step.goal, Goal::Assignment(_)) {
                route.push(Self::assignment(data, maps, &sites, step, seed)?);
                if let Some(region) = rules.permission_region() {
                    route.push(Self::solar_center(
                        &sites,
                        data,
                        maps,
                        seed,
                        region,
                        route.len(),
                    )?);
                }
            } else if step.mission_item_site().is_some() {
                route.push(Self::delivery_section(data, maps, step, seed, through)?);
            } else if !step.route_maps().is_empty() {
                let mut candidate = None;
                for name in step.route_maps() {
                    let area = Self::route_section(data, maps, &sites, step, name, seed);
                    if area.is_ok() {
                        candidate = Some(area);
                        break;
                    }
                    candidate = Some(area);
                }
                route.push(candidate.context("missing mission destination")??);
            }
            if step.has_start_site() {
                // Do not expose mission-only vehicles, traps or actors
                // before acceptance. Visited areas remain available.
                let site = route.get_mut(start).context("missing mission start site")?;
                site.encounter = Some((
                    crate::overmap::RegionCoord::new(i32::try_from(start + 1)?, 0),
                    Some(step.id.clone()),
                ));
            }
            ensure!(route.len() <= 16, "too many mission sites");
            current = rules
                .route_followup(step)
                .and_then(|key| rules.missions().get(key));
        }
        if let Some((map, region)) = rules
            .missions()
            .get(id)
            .and_then(MissionDefinition::farm_destination)
        {
            ensure!(
                region == crate::overmap::RegionCoord::new(i32::try_from(route.len() + 1)?, 0),
                "unexpected Isherwood approach"
            );
            route.push(Self::quest_section(data, maps, map, seed)?);
        }
        ensure!(
            route
                .iter()
                .rev()
                .skip(1)
                .all(|area| area.gate(Direction::East).is_some()),
            "disconnected mission route"
        );
        Ok(route)
    }

    fn scout_tower(
        sites: &SiteCatalog,
        data: &'a Catalog,
        maps: &MapLibrary,
        tower: &str,
        seed: u64,
    ) -> Result<Self> {
        // Keep all floors and the paired ramps to Barry's prison on z=2.
        let building = Self::new(sites, data, maps, tower, seed)?;
        ensure!(
            building
                .sections(2)
                .is_some_and(|s| s.iter().any(|p| p.map == "mi-go_scout_tower_3")),
            "missing prison floor"
        );
        Ok(building)
    }

    /// Carlos's smithy has no eastern exit. Reserve the south gate of the
    /// cabin for the rescue, and open the tower when Chris takes the lead.
    pub fn cabin_rescue(
        &self,
        data: &'a Catalog,
        maps: &MapLibrary,
        rules: &crate::community::CommunityCatalog,
    ) -> Result<Option<(RegionCoord, Self)>> {
        let Some(job) = rules.rescue_from_cabin() else {
            return Ok(None);
        };
        let tower = job.rescue_tower().context("missing rescue destination")?;
        let mut tower = Self::scout_tower(&data.site_catalog()?, data, maps, tower, self.seed)?;
        ensure!(
            self.id == "cabin_isherwood"
                && self.gate(Direction::South).is_some()
                && tower.gate(Direction::North).is_some(),
            "disconnected cabin rescue"
        );
        let at = RegionCoord::new(1, 1);
        tower.encounter = Some((at, Some(job.id.clone())));
        Ok(Some((at, tower)))
    }

    fn solar_center(
        sites: &SiteCatalog,
        data: &'a Catalog,
        maps: &MapLibrary,
        seed: u64,
        region: crate::overmap::RegionCoord,
        prior: usize,
    ) -> Result<Self> {
        ensure!(
            usize::try_from(region.x)? == prior + 1,
            "wrong merchant route"
        );
        let mut building = Self::from_site(
            &sites.solar_center()?,
            data,
            maps,
            "evac_center_8",
            seed,
            true,
        )?;
        ensure!(
            building.sections(1).is_some(),
            "missing refugee center roof"
        );
        {
            let lower = &building.floors[&0];
            let entry = building
                .gate(Direction::West)
                .context("missing center approach")?;
            let connected = lower.initial.map().connected_to(entry);
            let hall = lower
                .sections
                .iter()
                .find(|s| s.map == "evac_center_13")
                .context("missing stairwells")?;
            ensure!(
                [1, 21]
                    .into_iter()
                    .all(|x| hall.translate(Point { x, y: 15 }).is_some_and(&connected)),
                "unreachable center stairwells"
            );
        }
        building.encounter = Some((region, None));
        Ok(building)
    }

    fn office_tower(
        data: &'a Catalog,
        maps: &MapLibrary,
        sites: &SiteCatalog,
        seed: u64,
    ) -> Result<Self> {
        let area = Self::from_site(sites, data, maps, "office_tower", seed, true)?;
        {
            let ground = &area.floors[&0].initial;
            let connected = ground.map().connected_to(ground.player());
            ensure!(
                ground.instances().any(|item| {
                    ground.item_id(item.kind) == "record_accounting"
                        && item.position.is_some_and(|at| {
                            ground
                                .map()
                                .at(at)
                                .and_then(|cell| cell.furniture)
                                .is_some_and(|f| f.id == "f_counter")
                                && Direction::ALL
                                    .into_iter()
                                    .filter_map(|dir| at.neighbor(dir))
                                    .any(&connected)
                        })
                }),
                "missing accessible office accounts"
            );
            ensure!(area.floors.contains_key(&-1), "missing office garage");
        }
        Ok(area)
    }

    fn hospital_site(
        data: &'a Catalog,
        maps: &MapLibrary,
        sites: &SiteCatalog,
        quest: &MissionDefinition,
        seed: u64,
    ) -> Result<Self> {
        let mut building = Self::new(sites, data, maps, "hospital", seed)?;
        let ground = building
            .floors
            .get_mut(&0)
            .context("missing hospital floor")?;
        ensure!(
            ground.sections.iter().any(|s| s.map == "hospital_2"),
            "missing hospital entrance"
        );
        let section = ground
            .sections
            .iter()
            .find(|s| s.map == "hospital_5")
            .context("missing hospital laboratory")?;
        let console = section
            .translate(Point { x: 5, y: 16 })
            .context("invalid hospital console")?;
        let pad = section
            .translate(Point { x: 5, y: 17 })
            .context("invalid hospital machine")?;
        let map = ground.initial.map();
        ensure!(
            map.at(console).is_some_and(|c| c.terrain.id == "t_console")
                && map
                    .at(pad)
                    .and_then(|c| c.furniture)
                    .is_some_and(|f| f.id == "f_centrifuge"),
            "missing hospital console"
        );
        ground.initial.set_field_site(FieldSite {
            id: quest.id.clone(),
            at: console,
            targets: vec![],
            names: BTreeMap::new(),
            scanner: Some(pad),
        });
        Ok(building)
    }

    fn cult_cabin(
        data: &'a Catalog,
        maps: &MapLibrary,
        sites: &SiteCatalog,
        seed: u64,
    ) -> Result<Self> {
        use crate::overmap::Vertical;
        let area = Self::from_site(sites, data, maps, "Strange Cabin", seed, true)?;
        let surface = area.floors[&0].initial.map();
        let lower = &area
            .floors
            .get(&-1)
            .context("missing cabin cellar")?
            .initial;
        ensure!(
            squares(surface).any(|at| {
                surface.at(at).is_some_and(|c| Vertical::Down.available(c))
                    && lower
                        .map()
                        .at(at)
                        .is_some_and(|c| Vertical::Up.available(c))
            }),
            "missing cabin stairs"
        );
        ensure!(
            lower
                .instances()
                .any(|item| item.position.is_some() && lower.item_id(item.kind) == "etched_skull"),
            "missing carved skull"
        );
        Ok(area)
    }

    /// BN's only road meets the ranch in the south and a barbed fence
    /// closes the west. Arrive on the verge outside the fence, not halfway
    /// up the pasture where the way in leads around the northern end.
    fn follow_ranch_road(&mut self) -> Result<()> {
        let ground = &self.floors[&0].initial;
        let start = self.gates[3].context("no western side of the ranch")?;
        let connected = ground.map().connected_to(start);
        let verge = ground.map().height() - 2;
        let [east, west] =
            [Direction::East, Direction::West].map(|dir| gate_near(ground, dir, verge, &connected));
        (self.gates[1], self.gates[3]) = (east, west);
        ensure!(west.is_some(), "blocked southern verge of the ranch");
        Ok(())
    }

    fn route_section(
        data: &'a Catalog,
        maps: &MapLibrary,
        sites: &SiteCatalog,
        quest: &MissionDefinition,
        id: &str,
        seed: u64,
    ) -> Result<Self> {
        if id == "Occupied Lumbermill" {
            let area = Self::from_site(&sites.occupied_lumbermill()?, data, maps, id, seed, true)?;
            ensure!(area.sections(1).is_some(), "missing lumbermill roof");
            return Ok(area);
        }
        if quest.ranch_works() && matches!(id, "ranch_camp" | "ranch_camp_67") {
            let layout = sites.ranch_works(quest.whole_ranch())?;
            let mut area = Self::from_site(&layout, data, maps, "ranch_camp", seed, false)?;
            ensure!(area.sections(1).is_some(), "missing Tacoma roofs");
            if quest.whole_ranch() {
                area.follow_ranch_road()?;
            }
            return Ok(area);
        }
        if id == "homelesscamp" {
            return Self::quest_section(data, maps, id, seed);
        }
        let updates = quest.route_updates();
        use crate::community::Encounter;
        let mut analyzer = None;
        let mut generated = match quest.encounter() {
            Some(Encounter::Convoy) => maps.convoy_site(data, updates, seed)?,
            Some(Encounter::Prototype) => maps.prototype_site(data, updates, seed)?,
            Some(Encounter::Analyzer) => {
                let (lab, console, pad) = maps.analyzer_room(data, seed)?;
                analyzer = Some((console, pad));
                lab
            }
            _ => sites.mission_map(data, maps, id, updates, seed)?,
        };
        let section = generated
            .map
            .section
            .clone()
            .context("missing mission footprint")?;
        quest.place_start_mines(&mut generated.map, &section)?;
        generated.map.supply_drop = quest.encounter() == Some(Encounter::SupplyDrop);
        if quest.encounter() == Some(Encounter::Prison) {
            generated.prison_update(&section, updates, seed)?;
        }
        let anchor = match (analyzer, &quest.goal) {
            (Some((_, pad)), _) => pad,
            _ if quest.encounter() == Some(Encounter::Convoy) => {
                generated
                    .spawns
                    .iter()
                    .find(|s| s.id == "rmi2_corpse")
                    .context("missing convoy objective")?
                    .position
            }
            (_, Goal::Person { at, .. }) => {
                section.translate(*at).context("invalid contact position")?
            }
            (_, Goal::Item { item, .. }) => {
                if let Some(at) = quest.writ_anchor() {
                    // The merchant's counter is cut off by the edge of this
                    // single section. Route the entrance to the actual issuer.
                    section.translate(at).context("invalid trade counter")?
                } else {
                    generated
                        .spawns
                        .iter()
                        .find(|spawn| spawn.id == *item)
                        .map_or(Point { x: 12, y: 12 }, |spawn| spawn.position)
                }
            }
            _ => Point { x: 12, y: 12 },
        };
        let entry = entrance(&mut generated.map, anchor, false)?;
        entrance(&mut generated.map, entry, true)?;
        let rolls = generated.map.roll_mission_spawns(updates, seed)?;
        let mut initial = World::from_sector(generated, seed)?;
        for roll in rolls {
            let spawn = roll.spawn;
            ensure!(
                data.spawn_enabled(spawn.kind, &spawn.id),
                "mission population disabled by mod"
            );
            let at = section
                .translate(spawn.position)
                .context("invalid population position")?;
            for _ in 0..spawn.count {
                place_actor(&mut initial, at, entry, &spawn.id)?;
            }
        }
        if quest.encounter() == Some(Encounter::Convoy) {
            ensure!(
                initial.map().connected_to(entry)(anchor),
                "unreachable convoy objective"
            );
            initial.set_field_site(FieldSite {
                id: quest.id.clone(),
                at: anchor,
                targets: Vec::new(),
                names: BTreeMap::new(),
                scanner: None,
            });
            initial.reserve_convoy(quest)?;
        }
        if let Some((at, pad)) = analyzer {
            ensure!(
                initial.map().connected_to(entry)(pad),
                "unreachable scanner"
            );
            initial.set_field_site(FieldSite {
                id: quest.id.clone(),
                at,
                targets: Vec::new(),
                names: BTreeMap::new(),
                scanner: Some(pad),
            });
        }
        let gates = {
            let connected = initial.map().connected_to(entry);
            SIDES.map(|dir| gate(&initial, dir, &connected))
        };
        ensure!(gates[3].is_some(), "no western entrance to {id}");
        let ground = Floor {
            initial,
            sections: vec![section],
            offset: [0, 0],
        };
        Ok(Self {
            id: id.into(),
            seed,
            floors: BTreeMap::from([(0, ground)]),
            gates,
            encounter: None,
        })
    }
}

impl<'a> Building<'a> {
    fn photonics(
        data: &'a Catalog,
        maps: &MapLibrary,
        sites: &SiteCatalog,
        quest: &MissionDefinition,
        seed: u64,
    ) -> Result<Self> {
        use crate::overmap::Vertical;
        let make = |z| -> Result<Floor<'a>> {
            let f = sites.collapsed_floor(data, maps, z, quest.route_updates(), seed)?;
            Ok(Floor {
                offset: f.offset,
                sections: f.sections,
                initial: World::from_ruin(f.generated, seed)?,
            })
        };
        let ground = make(0)?;
        let lower = make(-1)?;
        let stairs = Point { x: 59, y: 27 };
        let gates = {
            let surface = ground.initial.map();
            ensure!(
                surface
                    .at(stairs)
                    .is_some_and(|c| Vertical::Down.available(c))
                    && lower
                        .initial
                        .map()
                        .at(stairs)
                        .is_some_and(|c| Vertical::Up.available(c)),
                "missing tower stairs"
            );
            let connected = surface.connected_to(stairs);
            SIDES.map(|dir| gate(&ground.initial, dir, &connected))
        };
        ensure!(
            gates[3].is_some() && gates[1].is_some(),
            "disconnected tower entrances"
        );
        Ok(Self {
            id: "office_tower_collapsed".into(),
            seed,
            floors: BTreeMap::from([(0, ground), (-1, lower)]),
            gates,
            encounter: None,
        })
    }
}
