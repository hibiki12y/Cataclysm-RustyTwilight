//! BN saves active monsters with the avatar, NPCs with the overmap, and
//! mission ownership in master.gsav. Join those ids before allocating CRT ids.
mod contained;
use super::super::monsters::pursuit::{Foes, Pursuit};
use super::super::monsters::{NativeMonster, RawMonster};
use super::limits::MAX_MONSTERS;
use super::{valid_id, Abs, Budget, ImportLimit, Inventory, Nearby, Point, Source, StartingItem};
use crate::world::community::{Resident, ResidentState};
use anyhow::{ensure, Context, Result};
pub(in crate::world::bn_save) use contained::{ContainedAnimal, ContainedCat, UNPLACED};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct Actors {
    #[serde(skip)]
    pub pending: Vec<super::spawns::Marker>,
    pub monsters: Vec<(Point, String, u16)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<NativeMonster>,
    /// Import only. The queue of creatures that follow the survivor on a
    /// stair is placed together with the other spawns.
    #[serde(skip)]
    pub stairs: Vec<super::spawns::Arrival>,
    pub residents: Vec<Resident>,
    /// Followers and active-mission givers outside the imported areas.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub absent: Vec<super::absent::Absent>,
    /// Import only. Seat assignments are resolved before storing this record.
    #[serde(skip)]
    pub aboard: std::collections::BTreeSet<i32>,
    pub labels: BTreeMap<u8, String>,
    /// Hordes that met this map. A horde of a released save is not stored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hordes: Vec<super::hordes::Horde>,
    /// Import only. Hordes wait here until their squares are known.
    #[serde(skip)]
    pub pending_hordes: super::hordes::Queue,
}

#[derive(Deserialize)]
struct City {
    x: i32,
    y: i32,
    size: u16,
}

#[derive(Deserialize)]
struct Region {
    #[serde(default)]
    cities: Vec<City>,
    #[serde(default)]
    monster_map: Vec<Value>,
    #[serde(default)]
    monster_groups: Vec<Value>,
    layers: Vec<Vec<(String, u32)>>,
    #[serde(default)]
    npcs: Vec<Value>,
    #[serde(default)]
    electric_grid_connections: Vec<Vec<Abs>>,
    #[serde(default)]
    fluid_grid_connections: Vec<Vec<Abs>>,
    #[serde(default)]
    fluid_grid_storage: Vec<super::fluids::Record>,
}

#[derive(Deserialize)]
struct Monster {
    pos_abs: Abs,
    mission_id: Option<i32>,
    typeid: String,
    hp: i32,
    #[serde(default)]
    friendly: i32,
    #[serde(flatten)]
    state: RawMonster,
    #[serde(default)]
    dead: bool,
    #[serde(default)]
    hallucination: bool,
}

/// The version of an overmap or `master.gsav` record, and its JSON.
pub(super) fn decode(bytes: &[u8]) -> Result<(u8, Value)> {
    let (header, data) = std::str::from_utf8(bytes)?
        .split_once('\n')
        .context("missing BN world header")?;
    let version = crate::world::bn_save::version::header(header, "world")?;
    Ok((version, serde_json::from_str(data)?))
}

fn field<T: serde::de::DeserializeOwned>(row: &Value, key: &str) -> Result<T> {
    serde_json::from_value(row[key].clone()).with_context(|| format!("invalid BN {key}"))
}

/// An overmap stores alternating local submap keys and individual actors.
/// Older records give only the position within a 12-square submap. A
/// creature outside the connected map must not consume an imported slot.
fn read_archive(
    [mx, my]: [i32; 2],
    rows: Vec<Value>,
    areas: &[&mut Nearby],
    archived: &mut Vec<Monster>,
) -> Result<()> {
    let mut pairs = rows.into_iter();
    while let Some(key) = pairs.next() {
        let [sx, sy, z]: Abs = serde_json::from_value(key)?;
        ensure!(
            (0..360).contains(&sx) && (0..360).contains(&sy) && (-10..=10).contains(&z),
            "invalid BN archived monster submap"
        );
        let mut row = pairs.next().context("missing BN archived monster")?;
        let x = (mx * 360 + sx) * 12;
        let y = (my * 360 + sy) * 12;
        if !areas
            .iter()
            .any(|a| a.saved_actor_position([x, y, z]).is_some())
        {
            continue;
        }
        if row.get("posx").is_some() && row.get("posy").is_some() {
            let dx: i32 = field(&row, "posx")?;
            let dy: i32 = field(&row, "posy")?;
            row["pos_abs"] =
                serde_json::to_value([x + dx.rem_euclid(12), y + dy.rem_euclid(12), z])?;
        }
        let actor: Monster = serde_json::from_value(row)?;
        let [ax, ay, az] = actor.pos_abs;
        ensure!(
            az == z
                && ax.div_euclid(12) == x.div_euclid(12)
                && ay.div_euclid(12) == y.div_euclid(12),
            "BN archived monster outside its submap"
        );
        if archived.len() >= MAX_MONSTERS {
            return Err(Budget::new(ImportLimit::Monsters).exceeded().into());
        }
        archived.push(actor);
    }
    Ok(())
}

impl Nearby {
    pub(in crate::world::bn_save) fn stock_counts(&self) -> impl Iterator<Item = u16> + '_ {
        self.actors
            .residents
            .iter()
            .chain(self.actors.absent.iter().map(|a| &a.resident))
            .flat_map(|r| r.stock.values().copied())
    }
    pub(in crate::world::bn_save) fn carried_stacks(
        &self,
    ) -> impl Iterator<Item = &[StartingItem]> {
        self.actors
            .states
            .iter()
            .map(|row| row.items.as_slice())
            .chain(
                self.actors
                    .residents
                    .iter()
                    .chain(self.actors.absent.iter().map(|a| &a.resident))
                    .filter_map(|r| r.state.as_ref())
                    .flat_map(|s| [s.weapon.as_slice(), s.worn.as_slice(), s.carried.as_slice()]),
            )
            // Materials of unfinished constructions count like carried items.
            .chain(
                self.extras
                    .iter()
                    .flat_map(|e| &e.sites)
                    .map(|(_, site)| site.parts.as_slice()),
            )
    }
    pub(super) fn saved_actor_position(&self, abs: Abs) -> Option<Point> {
        let p = self.local(abs)?;
        self.chunks
            .iter()
            .any(|c| {
                c.at.x / super::SUB == p.x / super::SUB && c.at.y / super::SUB == p.y / super::SUB
            })
            .then_some(p)
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn read_actors(
        &mut self,
        floors: &mut [Nearby],
        source: &mut Source,
        body: &Value,
        journal: &mut super::Journal,
        inventory: &mut Inventory<'_>,
        hordes: bool,
        keep_hallucinations: bool,
        mut fluids: Option<&mut super::fluids::Grids>,
        mut atlas: Option<&mut super::Atlas>,
        distant: bool,
        mut people: super::vehicles::Downstairs,
    ) -> Result<crate::world::settlement::Wiring> {
        let fleet = inventory.data.vehicle_catalog()?;
        let start = self.origin;
        let mut areas = std::iter::once(self)
            .chain(floors.iter_mut())
            .collect::<Vec<_>>();
        let mut wiring = super::wiring::Connections::new(areas.iter().map(|area| &**area));
        let expanded = areas.iter().any(|a| a.origin[..2] != start[..2]);
        let mut regions = std::collections::BTreeSet::new();
        for area in &areas {
            let (x0, y0) = (area.origin[0] / 24, area.origin[1] / 24);
            for my in y0.div_euclid(180)..=(y0 + 4).div_euclid(180) {
                for mx in x0.div_euclid(180)..=(x0 + 4).div_euclid(180) {
                    regions.insert((my, mx));
                }
            }
        }
        let mut archived = Vec::new();
        let mut residents = Budget::new(ImportLimit::Residents);
        for (my, mx) in regions {
            let Some(bytes) = source.read_region(&format!("o.{mx}.{my}"))? else {
                continue;
            };
            let (version, mut region) = decode(&bytes)?;
            crate::world::bn_save::version::region(&mut region, version);
            let region = Region::deserialize(region)?;
            read_archive([mx, my], region.monster_map, &areas, &mut archived)?;
            if hordes {
                super::hordes::read(region.monster_groups, &mut areas)?;
            }
            if let Some(atlas) = atlas.as_deref_mut() {
                atlas.read([mx, my], &region.layers)?;
            }
            for city in region.cities {
                journal.city([mx, my], [city.x, city.y], city.size)?;
            }
            wiring.read(
                mx,
                my,
                &region.electric_grid_connections,
                inventory.warnings,
            )?;
            if let Some(fluids) = fluids.as_deref_mut() {
                fluids.read(
                    [mx, my],
                    &region.fluid_grid_connections,
                    region.fluid_grid_storage,
                    inventory.data,
                    inventory.warnings,
                )?;
            }
            for area in &mut areas {
                let [ox, oy, z] = area.origin;
                let (x0, y0) = (ox / 24, oy / 24);
                if !(x0.div_euclid(180)..=(x0 + 4).div_euclid(180)).contains(&mx)
                    || !(y0.div_euclid(180)..=(y0 + 4).div_euclid(180)).contains(&my)
                {
                    continue;
                }
                let layer = region
                    .layers
                    .get((z + 10) as usize)
                    .context("missing BN overmap floor")?;
                let mut index = 0;
                for (id, n) in layer {
                    ensure!(
                        valid_id(id) && *n > 0 && *n <= 32400 - index,
                        "invalid BN overmap run"
                    );
                    for i in index..index + *n {
                        let dx = mx * 180 + (i % 180) as i32 - x0;
                        let dy = my * 180 + (i / 180) as i32 - y0;
                        if (0..5).contains(&dx)
                            && (0..5).contains(&dy)
                            && (!expanded
                                || area.chunks.iter().any(|c| {
                                    i32::from(c.at.x / 24) == dx && i32::from(c.at.y / 24) == dy
                                }))
                        {
                            area.actors.labels.insert((dy * 5 + dx) as u8, id.clone());
                        }
                    }
                    index += *n;
                }
                ensure!(index == 32400, "incomplete BN overmap");
            }
            if areas.iter().any(|a| a.deck_floors() > 0) {
                for n in &region.npcs {
                    people.take(field(n, "abs_pos")?);
                }
            }
            for n in region.npcs {
                let id: i32 = field(&n, "id")?;
                let abs = people.place(
                    areas.iter_mut().map(|area| &mut **area),
                    field(&n, "abs_pos")?,
                    Some(id),
                    fleet,
                    inventory.warnings,
                );
                let Some((area, position)) = areas
                    .iter_mut()
                    .find_map(|area| area.saved_actor_position(abs).map(|pos| (area, pos)))
                else {
                    if distant {
                        let attitude: i32 = if n["attitude"].is_null() {
                            if super::absent::wanted(journal, &n, id, 0) {
                                field(&n, "attitude")?
                            } else {
                                continue;
                            }
                        } else {
                            field(&n, "attitude")?
                        };
                        if super::absent::wanted(journal, &n, id, attitude) {
                            if let Some(health) = super::residents::profile::health(&n)? {
                                residents.take(1)?;
                                journal.contact(id, &n)?;
                                let mut stock = BTreeMap::new();
                                let state =
                                    ResidentState::read(&n, inventory, &mut stock, &health)?;
                                areas[0].actors.absent.push(super::absent::Absent {
                                    abs,
                                    resident: Resident {
                                        id,
                                        position: Point { x: 0, y: 0 },
                                        name: field(&n, "name")?,
                                        class: field(&n, "myclass")?,
                                        faction: field(&n, "my_fac")?,
                                        chat: field(&n["chatbin"], "first_topic")?,
                                        strength: field(&n, "str_max")?,
                                        health: health.torso,
                                        hostile: attitude == 10,
                                        follows: attitude == 3,
                                        stock,
                                        state: Some(state),
                                        job: None,
                                    },
                                });
                            }
                        }
                    }
                    continue;
                };
                let attitude: i32 = field(&n, "attitude")?;
                let Some(health) = super::residents::profile::health(&n)? else {
                    continue;
                };
                residents.take(1)?;
                journal.contact(id, &n)?;
                let mut stock = BTreeMap::new();
                let state = ResidentState::read(&n, inventory, &mut stock, &health)?;
                if n["in_vehicle"] == true {
                    area.actors.aboard.insert(id);
                }
                let follows = attitude == 3 && area.origin == start;
                if attitude == 3 && !follows {
                    inventory.warnings.insert(
                        "Followers in other areas guard their original position until recruited."
                            .into(),
                    );
                }
                area.actors.residents.push(Resident {
                    id,
                    position,
                    name: field(&n, "name")?,
                    class: field(&n, "myclass")?,
                    faction: field(&n, "my_fac")?,
                    chat: field(&n["chatbin"], "first_topic")?,
                    strength: field(&n, "str_max")?,
                    health: health.torso,
                    hostile: attitude == 10,
                    follows,
                    stock,
                    state: Some(state),
                    job: None,
                });
            }
        }
        areas[0]
            .actors
            .absent
            .sort_by_key(|entry| entry.resident.id);
        if areas
            .iter()
            .any(|area| !area.actors.residents.is_empty() || !area.actors.absent.is_empty())
        {
            inventory.warnings.insert("Whole trade goods remain merchant stock, separate from personal equipment. Mission selections and opinions are retained.".into());
        }
        // Read one monster at a time from the borrowed list. Its place in the
        // complete list still counts.
        let rows = body
            .get("active_monsters")
            .map(|v| v.as_array().context("invalid BN active monsters"))
            .transpose()?
            .map_or(&[][..], Vec::as_slice);
        // Creature_tracker::temporary_id indexes the complete active list,
        // before out-of-bounds, dead and temporary creatures are filtered.
        let player = &body["player"];
        let rider = player
            .get("mounted_creature")
            .map(|id| serde_json::from_value::<usize>(id.clone()))
            .transpose()?;
        let mut riding = false;
        super::super::actors::effects(&player["effects"], |id, bp, _, intensity, _| {
            if id == "riding" {
                ensure!(bp == "num_bp" && intensity == 1, "invalid BN riding effect");
                riding = true;
            }
            Ok(())
        })?;
        ensure!(riding == rider.is_some(), "missing BN rider link");
        if let Some(id) = rider {
            let m = rows.get(id).context("unknown BN mounted creature")?;
            let m = Monster::deserialize(m)?;
            ensure!(
                !m.dead
                    && !m.hallucination
                    && m.friendly == -1
                    && m.pos_abs == field::<Abs>(player, "abs_pos")?,
                "invalid BN rider position"
            );
            if let Some(owner) = body["active_monsters"][id].get("mounted_player_id") {
                ensure!(
                    owner.as_i64().is_some_and(|n| n > 0) && owner == &player["id"],
                    "invalid BN rider id"
                );
            }
        }
        let active = rows.len();
        let pursuit = crate::Wave::CURRENT.reaches(crate::world::gates::B_MONSTER_PURSUIT);
        let foes = Foes {
            survivor: player["id"].as_i64().and_then(|id| i32::try_from(id).ok()),
            residents: areas
                .iter()
                .flat_map(|a| a.actors.residents.iter().map(|r| r.id))
                .collect(),
        };
        let mut kept = Budget::new(ImportLimit::Monsters);
        let monsters = rows.iter().map(Monster::deserialize);
        for (index, m) in monsters.chain(archived.into_iter().map(Ok)).enumerate() {
            let mut m = m?;
            if rider != Some(index) {
                m.pos_abs = people.place(
                    areas.iter_mut().map(|area| &mut **area),
                    m.pos_abs,
                    None,
                    fleet,
                    inventory.warnings,
                );
            }
            let Some((area, pos)) = areas
                .iter_mut()
                .find_map(|area| area.saved_actor_position(m.pos_abs).map(|pos| (area, pos)))
            else {
                continue;
            };
            if m.dead || (m.hallucination && !keep_hallucinations) {
                continue;
            }
            kept.take(1)?;
            let raw = m.state.pursuit_fields();
            let mut state =
                m.state
                    .read(&m.typeid, pos, m.friendly, rider == Some(index), inventory)?;
            if pursuit {
                state.pursuit = Pursuit::read(
                    &raw,
                    pos,
                    |abs| area.local(abs),
                    &foes,
                    |text| {
                        inventory.warnings.insert(text.into());
                    },
                )?;
            }
            state.hallucination = m.hallucination;
            if rider == Some(index) {
                if let Some(gun) = inventory
                    .data
                    .monster_definition(&m.typeid)
                    .and_then(|d| d.mech_weapon.as_deref())
                {
                    let weapon = &player["weapon"];
                    ensure!(
                        weapon.is_null() || weapon["typeid"] == "null" || weapon["typeid"] == gun,
                        "mismatched BN mech weapon"
                    );
                    state.mech_mode = weapon
                        .get("mode")
                        .or_else(|| weapon["item_vars"].get("item::mode"))
                        .and_then(Value::as_str)
                        .filter(|mode| *mode != "DEFAULT")
                        .map(str::to_owned);
                }
            }
            state.archived = index >= active;
            if let Some(uid) = m.mission_id.filter(|&uid| uid != -1) {
                ensure!(uid > 0, "invalid BN monster mission");
                state.mission = Some((uid, m.pos_abs));
            }
            area.actors.states.push(state);
            area.actors.monsters.push((pos, m.typeid, m.hp.try_into()?));
        }
        // The creatures on the stair arrive once, on the floor of the survivor.
        let rows = body
            .get("stair_monsters")
            .filter(|_| pursuit)
            .map(|v| v.as_array().context("invalid BN stair monsters"))
            .transpose()?
            .map_or(&[][..], Vec::as_slice);
        for row in rows {
            let m = Monster::deserialize(row)?;
            if m.dead || m.hallucination {
                continue;
            }
            let floor = &mut *areas[0];
            let [x, y, _] = m.pos_abs;
            let Some(center) = floor.saved_actor_position([x, y, floor.origin[2]]) else {
                inventory
                    .warnings
                    .insert("A monster on the stairs outside the imported map was omitted.".into());
                continue;
            };
            kept.take(1)?;
            let raw = m.state.pursuit_fields();
            let mut state = m
                .state
                .read(&m.typeid, center, m.friendly, false, inventory)?;
            state.pursuit = Pursuit::read(
                &raw,
                center,
                |abs| floor.local(abs),
                &foes,
                |text| {
                    inventory.warnings.insert(text.into());
                },
            )?;
            if let Some(uid) = m.mission_id.filter(|&uid| uid != -1) {
                ensure!(uid > 0, "invalid BN monster mission");
                state.mission = Some((uid, m.pos_abs));
            }
            floor.actors.stairs.push(super::spawns::Arrival {
                kind: m.typeid,
                hp: m.hp,
                state,
            });
        }
        Ok(wiring.finish(inventory.warnings))
    }
}

impl Actors {
    pub(super) fn validate(&self, saved: impl Fn(Point) -> bool) -> Result<()> {
        ensure!(
            self.labels.iter().all(|(i, id)| *i < 25 && valid_id(id)),
            "invalid BN actors or overmap"
        );
        let mut ids = HashSet::new();
        let mut positions = HashSet::new();
        for r in &self.residents {
            ensure!(
                r.id > 0
                    && ids.insert(r.id)
                    && saved(r.position)
                    && positions.insert(r.position)
                    && super::absent::valid_resident(r),
                "invalid BN resident"
            );
        }
        super::absent::validate(&self.absent, |id| ids.insert(id))?;
        for horde in &self.hordes {
            ensure!(horde.valid(&saved), "invalid BN horde");
        }
        for (pos, id, hp) in &self.monsters {
            ensure!(
                saved(*pos) && positions.insert(*pos) && valid_id(id) && *hp > 0,
                "invalid BN monster"
            );
        }
        Ok(())
    }
}
