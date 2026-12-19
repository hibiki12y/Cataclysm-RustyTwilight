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
    pub(in crate::world) fn native_animal_destinations(&self) -> BTreeMap<i32, [i32; 3]> {
        if !self.includes_native_animals() {
            return BTreeMap::new();
        }
        [
            ("MISSION_ISHERWOOD_JESSE_1", "forest_thick"),
            ("MISSION_ISHERWOOD_JESSE_2", "forest_thick"),
            ("MISSION_ISHERWOOD_CLAIRE_3", "cabin_isherwood"),
            ("MISSION_RESCUE_DOG", "house"),
        ]
        .into_iter()
        .chain(
            self.includes_native_city()
                .then_some(("MISSION_KILL_ZOMBIE_MOM", "house")),
        )
        .flat_map(|(job, terrain)| self.assigned_sites(job, terrain))
        .collect()
    }

    pub(in crate::world) fn native_horde_destinations(&self) -> BTreeMap<i32, [i32; 3]> {
        if !self.includes_native_horde() {
            return BTreeMap::new();
        }
        self.assigned_sites("MISSION_KILL_HORDE_MASTER", "forest")
    }

    pub(in crate::world) fn native_tracker_destinations(&self) -> BTreeMap<i32, [i32; 3]> {
        if !self.includes_native_tracker() {
            return BTreeMap::new();
        }
        self.assigned_sites("MISSION_RECRUIT_TRACKER", "cabin")
    }

    /// Reveal only a verified overmap marker. The actual target may
    /// already have moved away from the site in the original game.
    fn assigned_sites(&self, job: &str, terrain: &str) -> BTreeMap<i32, [i32; 3]> {
        let Some(journal) = &self.missions else {
            return BTreeMap::new();
        };
        let sites: std::collections::BTreeSet<_> = self
            .saved_surface_sites(terrain)
            .map(|(_, tile)| tile)
            .collect();
        journal
            .records
            .iter()
            .filter_map(|(&uid, record)| {
                let tile = record.terms.target?;
                (record.status == super::QuestStatus::Active
                    && record.read_only.is_none()
                    && record.terms.type_id == job
                    && record.terms.step == 0
                    && (sites.contains(&tile)
                        || terrain == "house" && self.city_center_fallback(tile)))
                .then_some((uid, tile))
            })
            .collect()
    }

    /// A label obtained from an adjacent overmap does not imply the
    /// underlying squares were saved. Require at least one real submap.
    pub(super) fn saved_surface_sites<'a>(
        &'a self,
        terrain: &'a str,
    ) -> impl Iterator<Item = (&'a super::super::Nearby, [i32; 3])> + 'a {
        self.native_areas()
            .filter(|a| a.origin[2] == 0)
            .flat_map(move |area| {
                area.actors.labels.iter().filter_map(move |(&key, id)| {
                    let (dx, dy) = (key % 5, key / 5);
                    // BN random_house_in_city uses the house prefix.
                    // All other jobs here request an exact terrain type.
                    let matches = if terrain == "house" {
                        id == "house" || id.starts_with("house_")
                    } else {
                        matches_terrain(id, terrain)
                    };
                    if !matches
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

    /// Pick a loaded forest using the mission's overmap range. The four
    /// quadrants hold both the leader and its escorts, so require all four
    /// before allowing a new assignment to modify the map.
    pub fn native_horde_forest(&self, data: &Catalog, seed: u64) -> Result<Option<[i32; 3]>> {
        let Some([x, y, _]) = self.position().filter(|_| self.includes_native_horde()) else {
            return Ok(None);
        };
        let catalog = data.community_catalog()?;
        let Some(Goal::Assignment(task)) = catalog
            .missions()
            .get("MISSION_KILL_HORDE_MASTER")
            .map(|d| &d.goal)
        else {
            return Ok(None);
        };
        let Some([lo, hi]) = task.native_range.filter(|_| task.map == "forest") else {
            return Ok(None);
        };
        Ok(self.choose_pack_site([x, y], &task.map, [lo, hi], seed ^ 0x686f_7264_6500_0000))
    }

    /// Jobs can have overlapping search radii and use the same forest.
    /// Choose each destination on its own stream before the first turn.
    pub fn native_pack_sites(
        &self,
        data: &Catalog,
        seed: u64,
    ) -> Result<BTreeMap<String, [i32; 3]>> {
        let mut sites = BTreeMap::new();
        let Some([x, y, _]) = self.position().filter(|_| self.includes_native_packs()) else {
            return Ok(sites);
        };
        let catalog = data.community_catalog()?;
        for (job, terrain, tag) in [
            ("MISSION_ISHERWOOD_JESSE_1", "forest_thick", 1),
            ("MISSION_ISHERWOOD_JESSE_2", "forest_thick", 2),
            ("MISSION_ISHERWOOD_CLAIRE_3", "cabin_isherwood", 3),
        ] {
            let Some(Goal::Assignment(task)) = catalog.missions().get(job).map(|d| &d.goal) else {
                continue;
            };
            let Some(range) = task.native_range.filter(|_| task.map == terrain) else {
                continue;
            };
            let stream = seed ^ 0x6973_6865_7277_6400 ^ tag;
            if let Some(site) = self.choose_pack_site([x, y], terrain, range, stream) {
                sites.insert(job.into(), site);
            }
        }
        Ok(sites)
    }

    fn choose_pack_site(
        &self,
        [x, y]: [i32; 2],
        terrain: &str,
        [lo, hi]: [u16; 2],
        seed: u64,
    ) -> Option<[i32; 3]> {
        let mut sites = self
            .saved_surface_sites(terrain)
            .filter_map(|(area, tile @ [tx, ty, _])| {
                let distance = tx
                    .abs_diff(x.div_euclid(24))
                    .max(ty.abs_diff(y.div_euclid(24)));
                ((u32::from(lo)..=u32::from(hi)).contains(&distance)
                    && [(0, 0), (12, 0), (0, 12), (12, 12)]
                        .into_iter()
                        .all(|(dx, dy)| {
                            area.saved_actor_position([tx * 24 + dx, ty * 24 + dy, 0])
                                .is_some()
                        }))
                .then_some(tile)
            })
            .collect::<Vec<_>>();
        choose_site(&mut sites, seed)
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
        Ok(choose_site(&mut nearest, seed ^ 0x7472_6163_6b65_7200))
    }
}

pub(super) fn choose_site(sites: &mut [[i32; 3]], seed: u64) -> Option<[i32; 3]> {
    if sites.is_empty() {
        return None;
    }
    sites.sort_unstable();
    Some(sites[Random(seed).below(sites.len() as u64) as usize])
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
        native_animals: bool,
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
                    .chain(
                        save.caged_animals
                            .iter()
                            .flatten()
                            .filter(|_| {
                                goal == "MGOAL_FIND_MONSTER"
                                    && t.type_id == "MISSION_ISHERWOOD_CLAIRE_3"
                            })
                            .map(|entry| &entry.cat.state),
                    )
                    .filter_map(|m| m.mission.filter(|(id, _)| *id == uid).map(|(_, p)| p))
                    .collect();
                match goal {
                    // These mapgen jobs mark a whole pack. BN completes
                    // the singular goal on the first tagged death.
                    "MGOAL_KILL_MONSTER"
                        if native_animals
                            && !targets.is_empty()
                            && matches!(
                                t.type_id.as_str(),
                                "MISSION_ISHERWOOD_JESSE_1" | "MISSION_ISHERWOOD_JESSE_2"
                            ) =>
                    {
                        Some(HuntAny(targets))
                    }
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
