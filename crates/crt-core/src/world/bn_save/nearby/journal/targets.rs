//! Restore a pending step only when the same native target is actually loaded.
use super::super::consoles::Operation;
use super::{BnSave, MissionDefinition, NativeReport, Record};
use crate::{
    character::StartingItem,
    community::{Goal, NativeTarget, PersonGoal},
    random::Random,
    Catalog,
};
use anyhow::Result;
use std::collections::BTreeMap;

fn tagged(row: &StartingItem, uid: i32, file: &str) -> bool {
    row.mission_uid == Some(uid) && row.id == file && row.container.is_none()
        || row.contents.iter().any(|child| tagged(child, uid, file))
}

/// Match a BN terrain type, including its four rotations. A common
/// name prefix is insufficient (farm_2 and farm_20 are different types).
pub(super) fn matches_terrain(terrain: &str, wanted: &str) -> bool {
    terrain == wanted
        || ["_north", "_south", "_east", "_west"]
            .iter()
            .any(|suffix| terrain.strip_suffix(suffix) == Some(wanted))
}

impl BnSave {
    /// Only reveal the original overmap marker of an assigned tracker.
    /// The recruit may already have followed the survivor away from it.
    pub(in crate::world) fn native_tracker_destinations(&self) -> BTreeMap<i32, [i32; 3]> {
        let Some(journal) = self.missions.as_ref().filter(|j| j.native_tracker) else {
            return BTreeMap::new();
        };
        journal
            .records
            .iter()
            .filter_map(|(&uid, record)| {
                let terms = &record.terms;
                let tile = terms.target?;
                (record.status == super::QuestStatus::Active
                    && record.read_only.is_none()
                    && terms.type_id == "MISSION_RECRUIT_TRACKER"
                    && terms.target_npc_id.is_some_and(|id| id > 0)
                    && self
                        .saved_surface_sites("cabin")
                        .any(|(_, site)| site == tile))
                .then_some((uid, tile))
            })
            .collect()
    }

    /// A label obtained from an adjacent overmap does not imply the
    /// underlying squares were saved. Require at least one real submap.
    fn saved_surface_sites<'a>(
        &'a self,
        terrain: &'a str,
    ) -> impl Iterator<Item = (&'a super::super::Nearby, [i32; 3])> + 'a {
        self.native_areas()
            .filter(|a| a.origin[2] == 0)
            .flat_map(move |area| {
                area.actors.labels.iter().filter_map(move |(&key, id)| {
                    let (dx, dy) = (key % 5, key / 5);
                    if !matches_terrain(id, terrain)
                        || !area
                            .chunks
                            .iter()
                            .any(|c| c.at.x / 24 == u16::from(dx) && c.at.y / 24 == u16::from(dy))
                    {
                        return None;
                    }
                    let tx = area.origin[0].div_euclid(24) + i32::from(dx);
                    let ty = area.origin[1].div_euclid(24) + i32::from(dy);
                    Some((area, [tx, ty, 0]))
                })
            })
    }

    /// Resolve the nearest saved cabin from the imported survivor's overmap
    /// tile. A terrain label alone cannot supply the 12×12 submap containing
    /// the actor. Draw ties on a separate stream so no combat rolls move.
    pub fn native_tracker_cabin(&self, data: &Catalog, seed: u64) -> Result<Option<[i32; 3]>> {
        let Some([x, y, _]) = self.position().filter(|_| self.includes_native_tracker()) else {
            return Ok(None);
        };
        let rules = data.community_catalog()?;
        let Some(Goal::Person {
            action: PersonGoal::Recruit,
            template,
            map,
            at,
            site: None,
        }) = rules
            .missions()
            .get("MISSION_RECRUIT_TRACKER")
            .map(|d| &d.goal)
        else {
            return Ok(None);
        };
        if template != "tracker_gunslinger" || map != "cabin" {
            return Ok(None);
        }
        let mut nearest = Vec::new();
        let mut range = u32::MAX;
        for (area, [tx, ty, _]) in self.saved_surface_sites(map) {
            let distance = tx
                .abs_diff(x.div_euclid(24))
                .max(ty.abs_diff(y.div_euclid(24)));
            let point = [tx * 24 + i32::from(at.x), ty * 24 + i32::from(at.y), 0];
            if distance > range || area.saved_actor_position(point).is_none() {
                continue;
            }
            if distance < range {
                nearest.clear();
                range = distance;
            }
            nearest.push(point);
        }
        if nearest.is_empty() {
            return Ok(None);
        }
        nearest.sort_unstable();
        let mut rng = Random(seed ^ 0x7472_6163_6b65_7200);
        Ok(Some(nearest[rng.below(nearest.len() as u64) as usize]))
    }
}

impl Record {
    /// Only imported submaps can establish a destination. BN checks the
    /// current overmap tile at report time, never a permanent visited bit.
    pub(super) fn visit(
        def: &MissionDefinition,
        save: &BnSave,
        target: Option<[i32; 3]>,
    ) -> Option<NativeReport> {
        let (near, terrain) = match def.native_goal.as_str() {
            "MGOAL_GO_TO" => (Some(NativeReport::Near(target?)), None),
            "MGOAL_GO_TO_TYPE" => (None, Some(def.native_destination.as_deref()?)),
            _ => return None,
        };
        let mut tiles = std::collections::BTreeSet::new();
        for area in save.native_areas() {
            for chunk in &area.chunks {
                let p = chunk.at;
                let [ox, oy, z] = area.origin;
                let x = ox.checked_add(i32::from(p.x))?;
                let y = oy.checked_add(i32::from(p.y))?;
                let matches = if let Some(proof) = &near {
                    proof.at([x, y, z])
                } else {
                    let key = (p.y / 24 * 5 + p.x / 24) as u8;
                    area.actors
                        .labels
                        .get(&key)
                        .is_some_and(|id| matches_terrain(id, terrain.expect("terrain visit")))
                };
                if matches {
                    tiles.insert([x.div_euclid(24), y.div_euclid(24), z]);
                }
            }
        }
        (!tiles.is_empty()).then(|| NativeReport::Visit {
            terrain: terrain.map(str::to_owned),
            tiles,
        })
    }

    pub(super) fn target(
        &self,
        uid: i32,
        def: &MissionDefinition,
        save: &BnSave,
    ) -> Option<NativeTarget> {
        use NativeTarget::*;
        let t = &self.terms;
        let goal = def.native_goal.as_str();
        let sites = |op| {
            save.native_areas()
                .flat_map(|a| a.consoles(uid, op, save.turn))
                .filter(|&p| {
                    op == Operation::DownloadSoftware
                        || t.target
                            .filter(|&p| p != [i32::MIN; 3])
                            .map_or(true, |tile| NativeReport::Tile(tile).at(p))
                })
                .collect::<Vec<_>>()
        };
        match goal {
            "MGOAL_FIND_ANY_ITEM" => {
                let file = t.item_id.as_deref()?;
                match (t.type_id.as_str(), file) {
                    (
                        "MISSION_GET_SOFTWARE",
                        "software_hacking" | "software_math" | "software_useless"
                        | "software_medical",
                    )
                    | ("MISSION_SCIENCE_REP_2" | "MISSION_SCIENCE_REP_3", "software_lab_data") => {}
                    _ => return None,
                }
                let present = save
                    .profile()
                    .items
                    .iter()
                    .chain(
                        save.native_areas()
                            .flat_map(|a| a.ground.iter().flat_map(|(_, s)| s)),
                    )
                    .any(|i| tagged(i, uid, file));
                let consoles = sites(Operation::DownloadSoftware);
                (present || !consoles.is_empty()).then(|| Parcel {
                    file: file.into(),
                    consoles,
                })
            }
            "MGOAL_COMPUTER_TOGGLE" => {
                let install = match t.type_id.as_str() {
                    "MISSION_OLD_GUARD_NEC_COMMO_2" => false,
                    "MISSION_OLD_GUARD_NEC_COMMO_3" | "MISSION_OLD_GUARD_NEC_COMMO_4" => true,
                    _ => return None,
                };
                let consoles = sites(if install {
                    Operation::RepeaterMod
                } else {
                    Operation::CompleteDisableExternalPower
                });
                (!consoles.is_empty()).then_some(Console { install, consoles })
            }
            "MGOAL_KILL_MONSTER" | "MGOAL_KILL_MONSTERS" | "MGOAL_FIND_MONSTER" => {
                let targets: Vec<_> = save
                    .native_areas()
                    .flat_map(|a| &a.actors.states)
                    .filter_map(|m| m.mission.filter(|(id, _)| *id == uid).map(|(_, p)| p))
                    .collect();
                match goal {
                    "MGOAL_KILL_MONSTER" if targets.len() == 1 => Some(Hunt(targets)),
                    "MGOAL_KILL_MONSTERS"
                        if !targets.is_empty()
                            && usize::try_from(t.monster_kill_goal?).ok()? == targets.len() =>
                    {
                        Some(Hunt(targets))
                    }
                    "MGOAL_FIND_MONSTER" if !targets.is_empty() => Some(Animal(targets)),
                    _ => None,
                }
            }
            "MGOAL_TALK_TO_NPC" | "MGOAL_ASSASSINATE" | "MGOAL_RECRUIT_NPC" => {
                let id = t.target_npc_id.filter(|&id| id > 0 && id != t.npc_id)?;
                let n = save
                    .native_areas()
                    .flat_map(|a| &a.actors.residents)
                    .find(|n| n.id == id)?;
                match goal {
                    "MGOAL_TALK_TO_NPC" if !n.hostile => Some(Talk(id)),
                    "MGOAL_ASSASSINATE" if n.hostile => Some(Eliminate(id)),
                    "MGOAL_RECRUIT_NPC" if !n.hostile => Some(Recruit(id)),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}
