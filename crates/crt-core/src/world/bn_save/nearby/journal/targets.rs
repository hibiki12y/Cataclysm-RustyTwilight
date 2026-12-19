//! Restore a pending step only when the same native target is actually loaded.
use super::super::consoles::Operation;
use super::{BnSave, MissionDefinition, NativeReport, Record};
use crate::{character::StartingItem, community::NativeTarget};

fn tagged(row: &StartingItem, uid: i32, file: &str) -> bool {
    row.mission_uid == Some(uid) && row.id == file && row.container.is_none()
        || row.contents.iter().any(|child| tagged(child, uid, file))
}

impl Record {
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
