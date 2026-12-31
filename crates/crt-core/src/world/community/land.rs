//! Some reports hand a rectangle of ground to a faction. BN marks what lies
//! there at that moment. Here the ground itself belongs to the faction, and
//! the finished missions of a save say who holds which square.
use super::{data::effects, site_tiles, CommunityCatalog, MissionDefinition, State, World};
use crate::{Map, MapLibrary, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeSet, sync::Arc};

/// Corners in the coordinates of one unrotated map section.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(super) struct Claim {
    map: String,
    faction: String,
    from: Point,
    to: Point,
}

#[derive(Deserialize)]
struct Owner {
    id: String,
    x: Span,
    y: Span,
}

/// BN writes one coordinate as a number and a range as a pair.
#[derive(Clone, Copy, Deserialize)]
#[serde(untagged)]
enum Span {
    One(u16),
    Range([u16; 2]),
}

impl Span {
    fn ends(self, offset: u16) -> Result<(u16, u16)> {
        let [low, high] = match self {
            Self::One(n) => [n, n],
            Self::Range(ends) => ends,
        }
        .map(|n| offset.saturating_add(n));
        ensure!(low <= high && high < 24, "land outside its section");
        Ok((low, high))
    }
}

/// Read the owners in one update body and in the chunks nested in it. A
/// chunk's rectangle may be larger than the chunk.
fn read(map: &str, body: &Value, offset: Point, maps: &MapLibrary) -> Result<Vec<Claim>> {
    let mut claims = Vec::new();
    for nest in body["place_nested"].as_array().into_iter().flatten() {
        let chunks = nest["chunks"].as_array().context("missing land chunk")?;
        for id in chunks.iter().filter_map(Value::as_str) {
            let Ok(chunk) = maps.mission_chunk(id) else {
                continue;
            };
            if chunk.get("faction_owner").is_none() {
                continue;
            }
            ensure!(chunks.len() == 1, "random land owner in {id}");
            let at = Point {
                x: offset.x + u16::deserialize(&nest["x"])?,
                y: offset.y + u16::deserialize(&nest["y"])?,
            };
            claims.extend(read(map, chunk, at, maps)?);
        }
    }
    // BN settles ownership after everything else in the same body.
    for row in body["faction_owner"].as_array().into_iter().flatten() {
        let owner = Owner::deserialize(row)?;
        let (left, right) = owner.x.ends(offset.x)?;
        let (top, bottom) = owner.y.ends(offset.y)?;
        claims.push(Claim {
            map: map.into(),
            faction: owner.id,
            from: Point { x: left, y: top },
            to: Point {
                x: right,
                y: bottom,
            },
        });
    }
    Ok(claims)
}

impl CommunityCatalog {
    /// Resolve the owners before the route fingerprint is taken. Only
    /// campaigns of wave 1 and later ask for them.
    pub fn with_mission_land(mut self, maps: &MapLibrary) -> Result<Self> {
        for (id, job) in &mut Arc::make_mut(&mut self.0).missions {
            let update = match (&job.site.factory_end, &job.site.report) {
                (Some(end), _) => &end["update_mapgen"],
                (None, Some(update)) => update,
                (None, None) => continue,
            };
            let mut land = Vec::new();
            for row in effects(update) {
                if let Some(map) = row["om_terrain"].as_str() {
                    land.extend(
                        read(map, row, Point { x: 0, y: 0 }, maps)
                            .with_context(|| format!("invalid land in {id}"))?,
                    );
                }
            }
            job.site.land = land;
        }
        Ok(self)
    }
}

impl MissionDefinition {
    /// A report changes hands only where it also changed the map. The same
    /// job met outside its route leaves the ground as it was.
    fn land(&self) -> &[Claim] {
        if self.site.hub.is_empty() && self.site.worksites.is_empty() {
            &[]
        } else {
            &self.site.land
        }
    }
}

impl World<'_> {
    fn land_in(&self, state: &State, map: &Map<'_>) -> Vec<(String, Point, Point)> {
        let jobs: BTreeSet<_> = state.npcs.iter().flat_map(|n| &n.completed).collect();
        jobs.into_iter()
            .filter_map(|id| self.mission_definition(id))
            .flat_map(MissionDefinition::land)
            .filter_map(|claim| {
                let section = site_tiles::section(map, &claim.map)?;
                Some((
                    claim.faction.clone(),
                    section.translate(claim.from)?,
                    section.translate(claim.to)?,
                ))
            })
            .collect()
    }

    /// The name of the faction that holds a square, or its id when the
    /// world has no residents to know it by.
    pub fn land_owner(&self, at: Point) -> Option<&str> {
        let id = self.map.faction_owner(at)?;
        let known = self
            .community
            .as_ref()
            .and_then(|c| c.data.factions().get(id));
        Some(known.map_or(id, |faction| &faction.name))
    }

    /// The name of a faction that the residents know.
    pub(in crate::world) fn faction_title<'b>(&'b self, id: &'b str) -> Option<&'b str> {
        let community = self.community.as_ref()?;
        if let Some(f) = community.data.factions().get(id) {
            return Some(f.name.as_str());
        }
        // Independent residents keep `solo_<name>` in saves/reputation (#350).
        community
            .state
            .events
            .as_ref()
            .filter(|e| e.is_independent(id))
            .and_then(|_| id.strip_prefix("solo_"))
    }

    /// Bring every visited floor up to date after a report or an arrival.
    pub(super) fn claim_land(&mut self) {
        let Some(community) = &self.community else {
            return;
        };
        let state = &community.state;
        let active = self.land_in(state, &self.map);
        let parked: Vec<_> = self
            .zones
            .parked
            .iter()
            .map(|(id, zone)| (id.clone(), self.land_in(state, &zone.map)))
            .filter(|(id, land)| self.zones.parked[id].map.claims != *land)
            .collect();
        // The things on ground that changes hands now get its owner.
        let new_land = |old: &[(String, Point, Point)], land: &[(String, Point, Point)]| {
            land.iter()
                .filter(|claim| !old.contains(claim))
                .cloned()
                .collect::<Vec<_>>()
        };
        let marked = new_land(&self.map.claims, &active);
        self.map.claims = active;
        for (faction, a, b) in marked {
            self.own_ground(&faction, a, b);
        }
        for (id, land) in parked {
            let zone = self.zones.parked.get_mut(&id).expect("listed above");
            let marked = new_land(&zone.map.claims, &land);
            Arc::make_mut(zone).map.claims = land;
            for (faction, a, b) in marked {
                self.own_parked(&faction, &id, a, b);
            }
        }
    }

    /// A regenerated floor has no owners yet. The save under restoration
    /// is not in the world at this point.
    pub(super) fn restore_land(&self, state: &State, map: &mut Map<'_>) {
        map.claims = self.land_in(state, map);
    }
}
