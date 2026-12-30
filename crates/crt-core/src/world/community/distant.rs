//! Residents imported from outside the initially loaded BN bubble (N06).
//!
//! Each record stays in [`State::distant`] with its absolute coordinates and
//! imported metadata until the game draws the area covering that square, at
//! which point the resident is placed into that zone. Followers wait in
//! [`State::waiting_followers`] as guards while their zone is parked (so
//! `FOLLOWER` never sees a stranded follower) and switch to [`Duty::Follow`]
//! the moment the survivor enters that zone.

use super::super::bn_save::{Absent, Journal};
use super::super::gates;
use super::import::ImportedMeta;
use super::{Duty, NativeContact, Npc, Quest, QuestStatus, State, World};
use crate::{Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Side length of one generated BN area in map squares (`5 * 24`).
const AREA_SIDE: i32 = 120;

/// Public view of an unplaced imported resident and its global position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DistantResident {
    pub id: i32,
    pub name: String,
    pub abs: [i32; 3],
    pub follows: bool,
    pub quest: Option<String>,
}

/// Saved record of a resident waiting for its area to be generated.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Distant {
    pub abs: [i32; 3],
    pub resident: super::Resident,
    pub contact: NativeContact,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quests: Vec<Quest>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_dialogue_vars: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy_ally: bool,
}

impl Distant {
    fn from_absent(entry: &Absent, journal: Option<&Journal>) -> Self {
        let id = entry.resident.id;
        Self {
            abs: entry.abs,
            resident: entry.resident.clone(),
            contact: journal
                .map(|j| j.relationship(id))
                .unwrap_or_else(|| NativeContact {
                    follower: false,
                    trust: 0,
                    fear: 0,
                    value: 0,
                    anger: 0,
                    completed: 0,
                    failed: 0,
                    unavailable: 0,
                }),
            quests: journal.map(|j| j.quests(id)).unwrap_or_default(),
            has_dialogue_vars: journal.is_some_and(|j| j.has_dialogue_vars(id)),
            legacy_ally: journal.is_some_and(|j| j.legacy_ally(id)),
        }
    }

    fn meta(&self) -> ImportedMeta {
        ImportedMeta {
            contact: Some(self.contact.clone()),
            quests: self.quests.clone(),
            has_dialogue_vars: self.has_dialogue_vars,
            legacy_ally: self.legacy_ally,
        }
    }

    fn summary(&self) -> DistantResident {
        DistantResident {
            id: self.resident.id,
            name: self.resident.name.clone(),
            abs: self.abs,
            follows: self.resident.follows,
            quest: self.quests.first().map(|q| q.id.clone()),
        }
    }

    fn is_follower(&self) -> bool {
        (self.resident.follows || self.contact.follower) && !self.resident.hostile
    }

    pub(super) fn owed_credit(&self) -> u32 {
        self.resident
            .state
            .as_ref()
            .map_or(0, |s| s.owed.max(0) as u32)
    }

    pub(super) fn owed_debt(&self) -> u32 {
        self.resident
            .state
            .as_ref()
            .map_or(0, |s| s.owed.min(0).unsigned_abs())
    }

    pub(super) fn web_walker(&self) -> bool {
        self.resident.state.as_ref().is_some_and(|s| s.web_walker)
    }

    pub(super) fn has_native_job(&self) -> bool {
        self.quests.first().is_some_and(|q| q.native_uid.is_some())
    }

    pub(super) fn job_baseline(&self, current: &Npc) -> Npc {
        let mut base = current.clone();
        let mut jobs = self.quests.iter().cloned();
        base.quest = jobs.next();
        base.other_quests = jobs.collect();
        if let Some((_, remaining)) = self.resident.job {
            if let Some(job) = base.quest.as_mut() {
                job.status = QuestStatus::Active;
                job.accepted_at = Some(0);
                job.deadline = remaining.map(|t| u64::from(t) * u64::from(MOVES_PER_TURN));
            }
        }
        base
    }
}

fn covers(origin: [i32; 3], abs: [i32; 3]) -> Option<Point> {
    if abs[2] != origin[2] {
        return None;
    }
    let dx = abs[0] - origin[0];
    let dy = abs[1] - origin[1];
    ((0..AREA_SIDE).contains(&dx) && (0..AREA_SIDE).contains(&dy)).then_some(Point {
        x: dx as u16,
        y: dy as u16,
    })
}

fn same_json<T: Serialize>(a: &T, b: &T) -> bool {
    serde_json::to_value(a).ok() == serde_json::to_value(b).ok()
}

impl World<'_> {
    pub(super) fn distant_for_npc(&self, npc: &Npc) -> Option<&Distant> {
        self.community.as_ref()?.distant_for_template(&npc.template)
    }

    pub(super) fn distant_profile_baseline(&self, npc: &Npc) -> Option<super::Profile> {
        if !npc.alive() {
            return None;
        }
        let raw = self
            .distant_for_npc(npc)?
            .resident
            .state
            .as_ref()?
            .profile
            .as_deref()?
            .clone();
        let (profile, _) =
            Self::normalize_profile(raw, self.map.catalog(), self.in_wave(gates::NPC_SURVIVAL))
                .ok()?;
        (profile != super::Profile::default()).then_some(profile)
    }

    /// All imported followers and active-mission givers not yet placed on any
    /// visited map, ordered by BN resident id.
    pub fn distant_residents(&self) -> Vec<DistantResident> {
        let Some(c) = &self.community else {
            return Vec::new();
        };
        let mut out: Vec<_> = c.state.distant.iter().map(Distant::summary).collect();
        out.sort_by_key(|r| r.id);
        out
    }

    /// Imported followers (following or guarding allies in `player.followers`)
    /// not yet placed on any visited map, ordered by BN id.
    pub fn distant_followers(&self) -> Vec<DistantResident> {
        let Some(c) = &self.community else {
            return Vec::new();
        };
        let mut out: Vec<_> = c
            .state
            .distant
            .iter()
            .filter(|entry| entry.is_follower())
            .map(Distant::summary)
            .collect();
        out.sort_by_key(|r| r.id);
        out
    }

    /// Store absent BN residents before play starts so they wait for their
    /// generated area while keeping a verifiable immutable baseline.
    pub(in crate::world) fn register_absent_residents(
        &mut self,
        rows: &[Absent],
        journal: Option<&Journal>,
    ) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        ensure!(
            self.in_wave(gates::NPC_DISTANT_FOLLOWERS),
            "distant residents need the rules of this release"
        );
        let community = self.community.as_mut().context("community disabled")?;
        let mut list = Vec::with_capacity(rows.len());
        for row in rows {
            let entry = Distant::from_absent(row, journal);
            ensure!(
                community
                    .distant_start
                    .insert(entry.resident.id, entry.clone())
                    .is_none(),
                "duplicate absent BN resident"
            );
            list.push(entry);
        }
        list.sort_by_key(|entry| entry.resident.id);
        community.state.distant = list;
        Ok(())
    }

    /// Place any absent residents whose saved coordinate lies inside already-
    /// drawn imported zones during initial world setup. Because they enter
    /// `community.state.npcs` at `t = 0`, they are removed from `distant_start`.
    pub(in crate::world) fn place_distant_on_import(
        &mut self,
        zones: &[(String, [i32; 3], bool)],
    ) -> Result<()> {
        let mut placed_any = false;
        for (zone, origin, is_active) in zones {
            let placed = self.place_distant_in_zone(zone, *origin, *is_active)?;
            if !placed.is_empty() {
                placed_any = true;
                let community = self.community.as_mut().expect("enabled");
                for (id, bn_id, waiting) in placed {
                    community.distant_start.remove(&bn_id);
                    if waiting {
                        community.waiting_start.insert(id);
                    }
                }
            }
        }
        if placed_any && self.in_wave(gates::NPC_DIALOGUE_PROGRESS) {
            self.hand_over_variables();
        }
        Ok(())
    }

    /// Place any absent residents whose saved coordinate lies inside `zone`
    /// with BN origin `origin`. Returns `(npc_id, bn_id, waiting)` for each
    /// placed resident.
    pub(in crate::world) fn place_distant_in_zone(
        &mut self,
        zone: &str,
        origin: [i32; 3],
        is_active: bool,
    ) -> Result<Vec<(u32, i32, bool)>> {
        let Some(community) = self.community.as_mut() else {
            return Ok(Vec::new());
        };
        let mut here = Vec::new();
        let mut keep = Vec::with_capacity(community.state.distant.len());
        for entry in community.state.distant.drain(..) {
            if let Some(target) = covers(origin, entry.abs) {
                here.push((target, entry));
            } else {
                keep.push(entry);
            }
        }
        community.state.distant = keep;
        if here.is_empty() {
            return Ok(Vec::new());
        }
        here.sort_by_key(|(_, entry)| entry.resident.id);
        let mut placed = Vec::with_capacity(here.len());
        for (target, entry) in here {
            let at = self
                .nearest_free_resident_square(zone, target)
                .context("no free square for distant BN resident")?;
            let id = self.place_one_bn_resident(
                &entry.resident,
                zone,
                at,
                entry.meta(),
                is_active,
                u64::from(entry.resident.id as u32),
            )?;
            let hostile = self.npc(id).is_some_and(|n| n.hostile);
            let waiting = !is_active && entry.resident.follows && !hostile;
            if waiting {
                self.community
                    .as_mut()
                    .expect("enabled")
                    .state
                    .waiting_followers
                    .insert(id);
            }
            placed.push((id, entry.resident.id, waiting));
        }
        if self.in_wave(gates::NPC_DIALOGUE_PROGRESS) {
            self.hand_over_variables();
        }
        Ok(placed)
    }

    /// Switch any waiting distant followers in `zone` to [`Duty::Follow`] once
    /// the survivor actually enters that zone.
    pub(in crate::world) fn welcome_distant_followers(&mut self, zone: &str) {
        let Some(community) = self.community.as_mut() else {
            return;
        };
        let ready: Vec<u32> = community
            .state
            .waiting_followers
            .iter()
            .copied()
            .filter(|&id| {
                community
                    .state
                    .npcs
                    .get(id.saturating_sub(1) as usize)
                    .is_some_and(|n| n.zone == zone)
            })
            .collect();
        for id in ready {
            community.state.waiting_followers.remove(&id);
            if let Some(npc) = community.state.npcs.get_mut(id.saturating_sub(1) as usize) {
                if npc.alive() && !npc.hostile {
                    npc.duty = Duty::Follow;
                }
            }
        }
    }

    fn nearest_free_resident_square(&self, zone: &str, target: Point) -> Option<Point> {
        if self.spawn_square_free(zone, target) {
            return Some(target);
        }
        let map = self.zone_map(zone)?;
        (0..map.height())
            .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
            .filter(|&p| self.spawn_square_free(zone, p))
            .min_by_key(|p| (p.x.abs_diff(target.x).max(p.y.abs_diff(target.y)), p.y, p.x))
    }

    /// Verify saved unplaced residents, dynamically placed distant residents,
    /// and waiting followers against the post-redraw baseline and drawn zones.
    pub(super) fn validate_distant(&self, saved: &State) -> Result<()> {
        let community = self.community.as_ref().expect("enabled");
        let open = self.in_wave(gates::NPC_DISTANT_FOLLOWERS);
        ensure!(
            open || (saved.distant.is_empty() && saved.waiting_followers.is_empty()),
            "distant residents before their rules"
        );
        if !open {
            return Ok(());
        }
        let origins: Vec<[i32; 3]> = self
            .visited_zones()
            .filter_map(|zone| self.zone_map(zone)?.native.as_ref().map(|n| n.origin))
            .collect();
        let mut placed_distant: BTreeMap<i32, &Npc> = BTreeMap::new();
        for (i, n) in saved.npcs.iter().enumerate() {
            if let Some(expected) = community.distant_for_template(&n.template) {
                ensure!(
                    i >= community.state.npcs.len()
                        && placed_distant.insert(expected.resident.id, n).is_none()
                        && (n.exchanged() || n.strength == expected.resident.strength)
                        && n.native_contact.as_ref() == Some(&expected.contact),
                    "invalid or duplicated placed distant BN resident"
                );
            }
        }
        let mut saved_distant: BTreeMap<i32, &Distant> = BTreeMap::new();
        for entry in &saved.distant {
            let expected = community
                .distant_start
                .get(&entry.resident.id)
                .context("unknown distant BN resident")?;
            ensure!(
                saved_distant.insert(entry.resident.id, entry).is_none()
                    && same_json(entry, expected),
                "invalid or duplicated distant BN resident"
            );
        }
        ensure!(
            saved
                .distant
                .windows(2)
                .all(|w| w[0].resident.id < w[1].resident.id),
            "unsorted distant BN residents"
        );
        for (&bn_id, expected) in &community.distant_start {
            let covered = origins.iter().any(|&o| covers(o, expected.abs).is_some());
            if covered {
                ensure!(
                    placed_distant.contains_key(&bn_id) && !saved_distant.contains_key(&bn_id),
                    "missing or duplicated distant BN resident in drawn area"
                );
            } else {
                ensure!(
                    saved_distant.contains_key(&bn_id) && !placed_distant.contains_key(&bn_id),
                    "unexpectedly placed or missing distant BN resident"
                );
            }
        }
        for &id in &saved.waiting_followers {
            let npc = saved
                .npcs
                .get(id.checked_sub(1).context("invalid waiting follower")? as usize)
                .context("missing waiting follower")?;
            let allowed = if community.waiting_start.contains(&id) {
                true
            } else {
                community
                    .distant_for_template(&npc.template)
                    .is_some_and(|start| start.resident.follows)
            };
            ensure!(
                allowed
                    && npc.alive()
                    && !npc.hostile
                    && npc.zone != self.active_zone()
                    && npc.duty == Duty::Guard,
                "invalid waiting follower state"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapSpec, Survivor, Wave};
    use serde_json::json;

    /// `validate_distant` rejects a strength mismatch on an unexchanged placed
    /// distant resident, and accepts it once `features.stand` marks the body as
    /// exchanged via direct control (`P0-2`).
    #[test]
    fn validate_distant_allows_exchanged_strength_change() {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["......", "......"],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_community(data.community_catalog().unwrap())
            .unwrap();
        let id = w
            .spawn_npc("survivor_camper", Point { x: 2, y: 1 })
            .unwrap();
        w.map.native = Some(std::sync::Arc::new(crate::map::NativeFloor {
            bare: Default::default(),
            origin: [0, 0, 0],
            saved: !0,
            connections: [0; 6],
            offsets: BTreeMap::new(),
            sky: BTreeMap::new(),
            sites: std::sync::Arc::new(Vec::new()),
        }));
        let mut npc = w.npc(id).unwrap().clone();
        npc.template = "bn_resident_7".into();
        let contact = NativeContact {
            follower: true,
            trust: 0,
            fear: 0,
            value: 0,
            anger: 0,
            completed: 0,
            failed: 0,
            unavailable: 0,
        };
        npc.native_contact = Some(contact.clone());
        npc.strength = 10;
        let distant = Distant {
            abs: [0, 0, 0],
            resident: super::super::Resident {
                id: 7,
                position: Point { x: 0, y: 0 },
                name: npc.name.clone(),
                class: "NC_NONE".into(),
                faction: npc.faction.clone(),
                chat: "TALK_NONE".into(),
                strength: 10,
                health: [84, 84],
                hostile: false,
                follows: true,
                stock: BTreeMap::new(),
                job: None,
                state: None,
            },
            contact,
            quests: Vec::new(),
            has_dialogue_vars: false,
            legacy_ally: false,
        };
        let community = w.community.as_mut().unwrap();
        community.state.npcs.clear();
        community.distant_start.insert(7, distant);

        let mut saved = community.state.clone();
        npc.strength = 8;
        saved.npcs.push(npc.clone());
        assert!(w.validate_distant(&saved).is_err());

        saved.npcs[0].features.stand =
            Some(serde_json::from_value(json!({"dexterity": 8})).unwrap());
        assert!(w.validate_distant(&saved).is_ok());
    }
}
