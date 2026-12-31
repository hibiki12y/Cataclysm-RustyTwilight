//! A BN overmap keeps hordes as groups that wait for a submap to load. Each
//! group carries its species, place, size and the submap it is heading for.
//! A group spawns exactly its remaining size on the first load, so a member
//! that is already a creature of the save is never made again.
use super::{valid_id, Abs, Budget, ImportLimit, Inventory, Nearby, Point, SUB};
use crate::{random::Random, SpawnKind};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{super::monsters::RawMonster, limits::MAX_MONSTERS};

/// What an import keeps of a horde after it has met the map.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Horde {
    /// The monster group, or the species of an explicit roster.
    pub kind: String,
    /// The submap square where the horde waited.
    pub at: Point,
    /// The members of a saved roster, or BN's population: the budget that
    /// the packs of the group spend, so it can differ from the creature count.
    pub size: u16,
    /// Creatures that this horde made. A roster member without a square
    /// is not counted.
    pub placed: u16,
    /// The submap it was heading for, as BN saved it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Abs>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub interest: u8,
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

/// A horde that has been read and not yet placed. Import only.
#[derive(Clone, Debug)]
pub(super) struct Pending {
    horde: Horde,
    /// Individual members with a saved species. They replace the population.
    members: Vec<(String, Option<u16>)>,
}

#[derive(Deserialize)]
struct Member {
    typeid: String,
    /// Hit points of a member that was hurt before the horde was saved.
    #[serde(default)]
    hp: Option<i32>,
}

#[derive(Deserialize)]
struct Group {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    population: u32,
    #[serde(default)]
    horde: bool,
    #[serde(default)]
    target: Abs,
    #[serde(default)]
    interest: i32,
    #[serde(default)]
    monsters: Vec<Member>,
}

/// Queue the hordes of one overmap that wait on a saved submap.
pub(super) fn read(rows: Vec<Value>, areas: &mut [&mut Nearby]) -> Result<()> {
    for row in rows {
        let (group, places): (Group, Vec<Abs>) =
            serde_json::from_value(row).context("invalid BN monster group")?;
        if !group.horde {
            continue;
        }
        // A saved roster replaces the population, which BN would add again.
        let members: Vec<(String, Option<u16>)> = group
            .monsters
            .into_iter()
            .map(|m| (m.typeid, m.hp.and_then(|hp| u16::try_from(hp).ok())))
            .collect();
        let size = if members.is_empty() {
            group.population
        } else {
            members.len().try_into()?
        };
        let size = u16::try_from(size).context("invalid BN horde size")?;
        ensure!(
            valid_id(&group.kind) && members.iter().all(|(id, _)| valid_id(id)),
            "invalid BN horde"
        );
        if size == 0 {
            continue;
        }
        let target = (group.target != [0; 3]).then_some(group.target);
        for [x, y, z] in places {
            ensure!((-10..=10).contains(&z), "invalid BN horde floor");
            let abs = [
                x.checked_mul(i32::from(SUB)).context("invalid BN horde")?,
                y.checked_mul(i32::from(SUB)).context("invalid BN horde")?,
                z,
            ];
            let Some((area, at)) = areas
                .iter_mut()
                .find_map(|a| a.saved_actor_position(abs).map(|p| (a, p)))
            else {
                continue;
            };
            if area.actors.pending_hordes.len() >= MAX_MONSTERS {
                return Err(Budget::new(ImportLimit::Monsters).exceeded().into());
            }
            area.actors.pending_hordes.push(Pending {
                horde: Horde {
                    kind: group.kind.clone(),
                    at,
                    size,
                    placed: 0,
                    target,
                    interest: group.interest.clamp(0, 100) as u8,
                },
                members: members.clone(),
            });
        }
    }
    Ok(())
}

impl Horde {
    pub(super) fn valid(&self, saved: impl Fn(Point) -> bool) -> bool {
        valid_id(&self.kind)
            && self.size > 0
            && usize::from(self.placed) <= MAX_MONSTERS
            && saved(self.at)
            && self.interest <= 100
    }
}

impl Nearby {
    pub(in crate::world::bn_save) fn has_hordes(&self) -> bool {
        !self.actors.hordes.is_empty()
    }

    pub(in crate::world::bn_save) fn horde_summaries(&self) -> Vec<crate::OvermapHorde> {
        let [ox, oy, z] = self.origin;
        let side = i32::from(crate::overmap::SECTOR_SIZE);
        self.actors
            .hordes
            .iter()
            .filter(|h| h.size > 0)
            .map(|h| crate::OvermapHorde {
                at: [
                    (ox + i32::from(h.at.x)).div_euclid(side),
                    (oy + i32::from(h.at.y)).div_euclid(side),
                    z,
                ],
                size: h.size,
            })
            .collect()
    }

    /// Spawn every horde that waits on its submap, once. A square is
    /// never shared with a creature, a resident, the player or a vehicle.
    pub(super) fn place_hordes(
        &mut self,
        player: Abs,
        inventory: &mut Inventory<'_>,
        monsters: &mut Budget,
    ) -> Result<()> {
        let pending = std::mem::take(&mut self.actors.pending_hordes);
        if pending.is_empty() {
            return Ok(());
        }
        let data = inventory.data;
        let map = self.map(data, true)?;
        let mut occupied = self.occupied_squares(player)?;
        let [ox, oy, z] = self.origin;
        let mut rng = Random(
            (u64::from(ox as u32) << 32 | u64::from(oy as u32))
                ^ u64::from(z as u32).rotate_left(29)
                ^ u64::from(inventory.turn).rotate_left(7)
                ^ 0x6f76_6572_6d61_7000,
        );
        for Pending { mut horde, members } in pending {
            let size = u64::from(horde.size);
            let kinds: Vec<(String, Option<u16>)> = if members.is_empty() {
                if !data.groups.contains(&horde.kind) {
                    inventory
                        .warnings
                        .insert("Hordes of an unknown monster group were omitted.".into());
                    continue;
                }
                data.groups
                    .population(&horde.kind, size, &mut rng)?
                    .into_iter()
                    .filter(|s| s.kind == SpawnKind::Monster)
                    .flat_map(|s| std::iter::repeat((s.id, None)).take(s.count as usize))
                    .collect()
            } else {
                members
            };
            let home = Point {
                x: horde.at.x / SUB * SUB,
                y: horde.at.y / SUB * SUB,
            };
            for (kind, hurt) in kinds {
                let def = data
                    .monster_definition(&kind)
                    .with_context(|| format!("unknown BN horde monster {kind}"))?;
                ensure!(
                    def.hp > 0
                        && def.attack_cost > 0
                        && data.spawn_enabled(SpawnKind::Monster, &kind),
                    "invalid BN horde monster {kind}"
                );
                let open: Vec<Point> = (0..SUB * SUB)
                    .map(|i| Point {
                        x: home.x + i % SUB,
                        y: home.y + i / SUB,
                    })
                    .filter(|p| {
                        !occupied.contains(p)
                            && map.standing_cost(*p).is_some()
                            && map.at(*p).is_some_and(|c| def.allows_water_depth(c))
                    })
                    .collect();
                if open.is_empty() {
                    inventory
                        .warnings
                        .insert("Some BN horde members found no free square.".into());
                    break;
                }
                let at = open[rng.below(open.len() as u64) as usize];
                monsters.take(1)?;
                let state = RawMonster::default().read(&kind, at, 0, false, inventory)?;
                occupied.insert(at);
                let hp = hurt
                    .filter(|hp| (1..=def.hp).contains(hp))
                    .unwrap_or(def.hp);
                self.actors.monsters.push((at, kind, hp));
                self.actors.states.push(state);
                horde.placed += 1;
            }
            self.actors.hordes.push(horde);
        }
        Ok(())
    }
}

pub(super) type Queue = Vec<Pending>;
