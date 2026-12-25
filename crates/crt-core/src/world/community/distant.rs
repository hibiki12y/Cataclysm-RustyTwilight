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
use super::{Duty, NativeContact, Quest, State, World};
use crate::Point;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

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

    /// Imported followers not yet placed on any visited map, ordered by BN id.
    pub fn distant_followers(&self) -> Vec<DistantResident> {
        self.distant_residents()
            .into_iter()
            .filter(|r| r.follows)
            .collect()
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

    /// Place any absent residents whose saved coordinate lies inside the newly
    /// generated parked zone `zone` with BN origin `origin`.
    pub(in crate::world) fn place_distant_in_zone(
        &mut self,
        zone: &str,
        origin: [i32; 3],
    ) -> Result<()> {
        let Some(community) = self.community.as_mut() else {
            return Ok(());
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
            return Ok(());
        }
        here.sort_by_key(|(_, entry)| entry.resident.id);
        for (target, entry) in here {
            let at = self
                .nearest_free_resident_square(zone, target)
                .context("no free square for distant BN resident")?;
            let id = self.place_one_bn_resident(
                &entry.resident,
                zone,
                at,
                entry.meta(),
                false,
                u64::from(entry.resident.id as u32),
            )?;
            let hostile = self.npc(id).is_some_and(|n| n.hostile);
            if entry.resident.follows && !hostile {
                self.community
                    .as_mut()
                    .expect("enabled")
                    .state
                    .waiting_followers
                    .insert(id);
            }
        }
        if self.in_wave(gates::NPC_DIALOGUE_PROGRESS) {
            self.hand_over_variables();
        }
        Ok(())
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

    /// Verify saved unplaced residents and waiting followers against the
    /// post-redraw baseline.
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
        ensure!(
            same_json(&saved.distant, &community.state.distant),
            "changed distant BN residents"
        );
        let placed_templates: std::collections::BTreeSet<&str> =
            saved.npcs.iter().map(|n| n.template.as_str()).collect();
        for entry in &saved.distant {
            let expected = community
                .distant_start
                .get(&entry.resident.id)
                .context("unknown distant BN resident")?;
            let template = format!("bn_resident_{}", entry.resident.id);
            ensure!(
                same_json(entry, expected) && !placed_templates.contains(template.as_str()),
                "invalid or duplicated distant BN resident"
            );
        }
        for &id in &saved.waiting_followers {
            let npc = saved
                .npcs
                .get(id.checked_sub(1).context("invalid waiting follower")? as usize)
                .context("missing waiting follower")?;
            let bn_id: i32 = npc
                .template
                .strip_prefix("bn_resident_")
                .and_then(|s| s.parse().ok())
                .context("non-BN waiting follower")?;
            let start = community
                .distant_start
                .get(&bn_id)
                .context("unknown waiting follower")?;
            ensure!(
                start.resident.follows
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
