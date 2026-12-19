//! BN saves active monsters with the avatar, NPCs with the overmap, and
//! mission ownership in master.gsav. Join those ids before allocating CRT ids.
use super::super::monsters::{NativeMonster, RawMonster};
use super::{valid_id, Abs, Inventory, Nearby, Point, Source, StartingItem};
use crate::world::community::{Resident, ResidentState};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct Actors {
    pub monsters: Vec<(Point, String, u16)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<NativeMonster>,
    pub residents: Vec<Resident>,
    pub labels: BTreeMap<u8, String>,
}

#[derive(Deserialize)]
struct Region {
    layers: Vec<Vec<(String, u32)>>,
    #[serde(default)]
    npcs: Vec<Value>,
}

#[derive(Deserialize)]
struct Monster {
    pos_abs: Abs,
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

#[derive(Deserialize)]
struct Mission {
    uid: i32,
    type_id: String,
    npc_id: i32,
    player_id: i32,
    status: String,
    deadline: i64,
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    let (header, data) = std::str::from_utf8(bytes)?
        .split_once('\n')
        .context("missing BN world header")?;
    ensure!(
        matches!(header.trim_end(), "# version 29" | "# version 30"),
        "unsupported BN world version"
    );
    Ok(serde_json::from_str(data)?)
}

fn field<T: serde::de::DeserializeOwned>(row: &Value, key: &str) -> Result<T> {
    serde_json::from_value(row[key].clone()).with_context(|| format!("invalid BN {key}"))
}

fn assignments(
    source: &mut Source,
    body: &Value,
    turn: u32,
    warnings: &mut BTreeSet<String>,
) -> Result<BTreeMap<i32, (String, Option<u32>)>> {
    let player = &body["player"];
    let mut pending: BTreeSet<i32> = player
        .get("active_missions")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()?
        .unwrap_or_default();
    let mut jobs = BTreeMap::new();
    let Some(bytes) = source.read("master.gsav")? else {
        ensure!(
            pending.is_empty(),
            "missing BN master.gsav for assigned missions"
        );
        return Ok(jobs);
    };
    let master: Value = decode(&bytes)?;
    let missions: Vec<Mission> = field(&master, "active_missions")?;
    let mut seen = HashSet::new();
    for job in missions {
        ensure!(seen.insert(job.uid), "duplicate BN mission id");
        if !pending.remove(&job.uid) {
            continue;
        }
        ensure!(
            job.status == "in_progress"
                && job.player_id == field::<i32>(player, "id")?
                && valid_id(&job.type_id),
            "invalid BN mission assignment"
        );
        let remaining = match job.deadline {
            0 => None,
            t if t >= i64::from(turn) => Some(u32::try_from(t - i64::from(turn))?),
            _ => {
                warnings.insert("Expired BN missions omitted.".into());
                continue;
            }
        };
        if jobs.insert(job.npc_id, (job.type_id, remaining)).is_some() {
            warnings.insert("Only one assigned mission per resident is supported.".into());
        }
    }
    ensure!(pending.is_empty(), "unknown BN active mission id");
    Ok(jobs)
}

impl Nearby {
    pub(in crate::world::bn_save) fn stock_counts(&self) -> impl Iterator<Item = u16> + '_ {
        self.actors
            .residents
            .iter()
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
                    .filter_map(|r| r.state.as_ref())
                    .flat_map(|s| [s.weapon.as_slice(), s.worn.as_slice(), s.carried.as_slice()]),
            )
    }
    pub(super) fn read_actors(
        &mut self,
        floors: &mut [Nearby],
        source: &mut Source,
        body: &Value,
        turn: u32,
        inventory: &mut Inventory<'_>,
    ) -> Result<()> {
        let mut jobs = assignments(source, body, turn, inventory.warnings)?;
        let [ox, oy, start] = self.origin;
        let mut areas = std::iter::once(self)
            .chain(floors.iter_mut())
            .collect::<Vec<_>>();
        let (x0, y0) = (ox / 24, oy / 24);
        for my in y0.div_euclid(180)..=(y0 + 4).div_euclid(180) {
            for mx in x0.div_euclid(180)..=(x0 + 4).div_euclid(180) {
                let Some(bytes) = source.read(&format!("o.{mx}.{my}"))? else {
                    continue;
                };
                let region: Region = decode(&bytes)?;
                for area in &mut areas {
                    let z = area.origin[2];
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
                            if (0..5).contains(&dx) && (0..5).contains(&dy) {
                                area.actors.labels.insert((dy * 5 + dx) as u8, id.clone());
                            }
                        }
                        index += *n;
                    }
                    ensure!(index == 32400, "incomplete BN overmap");
                }
                for n in region.npcs {
                    let abs = field(&n, "abs_pos")?;
                    let Some((area, position)) = areas
                        .iter_mut()
                        .find_map(|area| area.local(abs).map(|pos| (area, pos)))
                    else {
                        continue;
                    };
                    let (cur, max): (u16, u16) = (
                        field(&n["body"]["torso"], "hp_cur")?,
                        field(&n["body"]["torso"], "hp_max")?,
                    );
                    if cur == 0 {
                        continue;
                    }
                    ensure!(cur <= max, "invalid BN resident health");
                    let id: i32 = field(&n, "id")?;
                    let attitude: i32 = field(&n, "attitude")?;
                    let mut stock = BTreeMap::new();
                    let state = ResidentState::read(&n, inventory, &mut stock)?;
                    let follows = attitude == 3 && area.origin[2] == start;
                    if attitude == 3 && !follows {
                        inventory.warnings.insert("Followers on other floors guard their original position until recruited.".into());
                    }
                    area.actors.residents.push(Resident {
                        id,
                        position,
                        name: field(&n, "name")?,
                        class: field(&n, "myclass")?,
                        faction: field(&n, "my_fac")?,
                        chat: field(&n["chatbin"], "first_topic")?,
                        strength: field(&n, "str_max")?,
                        health: [cur, max],
                        hostile: attitude == 10,
                        follows,
                        stock,
                        state: Some(state),
                        job: jobs.remove(&id),
                    });
                }
            }
        }
        if !jobs.is_empty() {
            inventory
                .warnings
                .insert("BN missions without a local giver were omitted.".into());
        }
        if areas.iter().any(|area| !area.actors.residents.is_empty()) {
            inventory.warnings.insert("NPCs use torso health. Whole trade goods remain merchant stock, separate from personal equipment. Dialogue progress resets.".into());
        }
        let monsters: Vec<Monster> = body
            .get("active_monsters")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?
            .unwrap_or_default();
        for m in monsters {
            let Some((area, pos)) = areas
                .iter_mut()
                .find_map(|area| area.local(m.pos_abs).map(|pos| (area, pos)))
            else {
                continue;
            };
            if m.dead || m.hallucination {
                continue;
            }
            if m.friendly > 0 {
                inventory
                    .warnings
                    .insert("Temporarily friendly BN monsters were omitted.".into());
                continue;
            }
            let state = m.state.read(&m.typeid, pos, m.friendly < 0, inventory)?;
            area.actors.states.push(state);
            area.actors.monsters.push((pos, m.typeid, m.hp.try_into()?));
        }
        Ok(())
    }
}

impl Actors {
    pub(super) fn validate(&self, saved: impl Fn(Point) -> bool) -> Result<()> {
        ensure!(
            self.labels.iter().all(|(i, id)| *i < 25 && valid_id(id))
                && self.residents.len() <= 256
                && self.monsters.len() <= 4096,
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
                    && (1..=40).contains(&r.strength)
                    && r.health[0] > 0
                    && r.health[0] <= r.health[1]
                    && !r.name.trim().is_empty()
                    && [&r.name, &r.class, &r.chat, &r.faction]
                        .into_iter()
                        .all(|v| valid_id(v))
                    && !(r.follows && r.hostile)
                    && r.stock.len() <= 256
                    && r.stock.iter().all(|(k, n)| valid_id(k) && *n > 0)
                    && r.job.as_ref().map_or(true, |(id, _)| valid_id(id)),
                "invalid BN resident"
            );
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
