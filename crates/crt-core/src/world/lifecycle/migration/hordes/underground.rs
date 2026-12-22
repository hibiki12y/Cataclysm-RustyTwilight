//! Packs in the sewers under a city and in the subway under the arterial
//! roads. A pack stays on its floor and in the dug-out regions of it. BN only
//! stores the floor and walks its groups through empty rock as well.
//!
//! Everything here has its own random stream, so the packs above ground draw
//! the same numbers with and without the packs below.
use super::*;
use crate::{fingerprint::Fingerprint, overmap::LevelCoord};
use std::collections::{HashMap, VecDeque};

const SEWER: i8 = -1;
/// The platform of BN's `sub_station` lies below its sewer floor.
const SUBWAY: i8 = -2;
/// How far a detour may leave the box around both ends. The arterials are
/// 14 submaps apart, so the next crossing is always inside.
const DETOUR: i64 = 16;
/// Far more than a signal and the longest detour together.
const TETHER: u64 = 128;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Underground {
    pub(super) rolls: Random,
    pub(super) packs: Vec<Pack>,
}

/// The floors that were dug out without asking for a map: the tunnels and
/// every basement, cave or lab that a survivor has already opened.
pub(super) struct Tunnels {
    frontier: Frontier,
    visited: BTreeSet<LevelCoord>,
}

impl Tunnels {
    pub(super) fn new<'z>(frontier: Frontier, zones: impl Iterator<Item = &'z String>) -> Self {
        Self {
            frontier,
            visited: zones
                .filter_map(|id| LevelCoord::travel_zone(id))
                .filter(|level| level.z < 0)
                .collect(),
        }
    }

    /// Everything else below ground is solid rock.
    pub(super) fn open(&self, region: RegionCoord, z: i8) -> bool {
        let tunnel = match z {
            SEWER => self.frontier.kind(region) == RegionKind::City,
            SUBWAY => {
                let hub = self.frontier.city_center(region);
                hub.x == region.x || hub.y == region.y
            }
            _ => false,
        };
        tunnel || self.visited.contains(&LevelCoord { region, z })
    }

    /// The shortest way through open regions, without cutting the corner of
    /// a closed one. It ends at the goal or at the closest square to it that
    /// can be reached, and is empty when the start is already the closest.
    fn route(&self, z: i8, from: Submap, goal: Submap) -> Vec<Submap> {
        let (x, y) = (from.0.min(goal.0), from.1.min(goal.1));
        let (right, bottom) = (from.0.max(goal.0), from.1.max(goal.1));
        let mut regions = HashMap::new();
        let mut open = |at: Submap| {
            (x - DETOUR..=right + DETOUR).contains(&at.0)
                && (y - DETOUR..=bottom + DETOUR).contains(&at.1)
                && at.valid()
                && *regions
                    .entry((at.0.div_euclid(2), at.1.div_euclid(2)))
                    .or_insert_with(|| self.open(at.region(), z))
        };
        let mut previous = BTreeMap::from([(from, from)]);
        let mut queue = VecDeque::from([from]);
        // Not `distance`, which rounds and would call a diagonal a neighbor.
        let gap = |at: Submap| at.0.abs_diff(goal.0).pow(2) + at.1.abs_diff(goal.1).pow(2);
        let mut best = (gap(from), from);
        while let Some(at) = queue.pop_front() {
            // Equal distances keep the one that takes fewer steps.
            if gap(at) < best.0 {
                best = (gap(at), at);
            }
            if at == goal {
                break;
            }
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let next = Submap(at.0 + dx, at.1 + dy);
                    if !previous.contains_key(&next)
                        && open(next)
                        && open(Submap(next.0, at.1))
                        && open(Submap(at.0, next.1))
                    {
                        previous.insert(next, at);
                        queue.push_back(next);
                    }
                }
            }
        }
        let mut path = Vec::new();
        let mut at = best.1;
        while at != from {
            path.push(at);
            at = previous[&at];
        }
        path.reverse();
        path
    }
}

impl Pack {
    /// A wish that lies in the rock becomes the closest place on this floor.
    fn settle(&mut self, tunnels: &Tunnels) {
        self.target = tunnels
            .route(self.z, self.pos, self.target)
            .last()
            .copied()
            .unwrap_or(self.pos);
    }
}

impl Hordes {
    /// The same cities that send hordes over land can have a pack in their
    /// sewer and one at their subway station. BN draws its static groups
    /// there from one to six points for a single tile. A pack gathers two
    /// such tiles. It consists of zombies, as BN lets nothing else join.
    pub(super) fn add_underground(&mut self, data: &Catalog, seed: u64) -> Result<()> {
        let mut rolls = Random(seed ^ 0x686f_7264_6573_0003);
        let mut drops = Random(seed ^ 0x686f_7264_6573_0004);
        let mut rules = Fingerprint::new();
        rules.record(&self.rules)?;
        let frontier = Frontier::new(seed);
        let tunnels = Tunnels::new(frontier, std::iter::empty());
        let roster = Arc::make_mut(&mut self.roster);
        let mut packs = Vec::new();
        for x in -1..=1 {
            for y in -1..=1 {
                if x == 0 && y == 0 {
                    continue;
                }
                let pos = Submap::center(frontier.city_center(RegionCoord::new(x * 7, y * 7)));
                for z in [SEWER, SUBWAY] {
                    if rolls.below(16) == 0 {
                        continue;
                    }
                    let quantity = 2 + rolls.below(6) + rolls.below(6);
                    let members =
                        roster::draw(data, quantity, &mut rolls, &mut drops, roster, &mut rules)?;
                    if members.is_empty() {
                        continue;
                    }
                    let mut pack = Pack {
                        pos,
                        z,
                        target: pos.offset(&mut rolls, 10),
                        interest: 30,
                        city: rolls.below(2) == 0,
                        members,
                    };
                    pack.settle(&tunnels);
                    packs.push(pack);
                }
            }
        }
        rules.record(&packs)?;
        self.rules = rules.finish();
        self.underground = Some(Underground { rolls, packs });
        Ok(())
    }
}

impl Underground {
    /// A pack never changes its floor, takes in nobody on the way and never
    /// stands in rock. The checks for every pack follow in `restored_hordes`.
    pub(super) fn check(&self, origin: &Self, tunnels: &Tunnels) -> Result<()> {
        let floors = origin
            .packs
            .iter()
            .flat_map(|p| p.members.iter().map(|&uid| (uid, p.z)))
            .collect::<BTreeMap<_, _>>();
        for pack in &self.packs {
            ensure!(
                pack.pos.valid()
                    && pack.target.valid()
                    && pack.pos.distance(pack.target) <= TETHER
                    && tunnels.open(pack.pos.region(), pack.z)
                    && tunnels.open(pack.target.region(), pack.z)
                    && pack
                        .members
                        .iter()
                        .all(|uid| floors.get(uid) == Some(&pack.z)),
                "invalid underground horde"
            );
        }
        Ok(())
    }

    /// One tick of 150 seconds. There is no forest that slows a tunnel pack.
    pub(super) fn advance(&mut self, tunnels: &Tunnels, roster: &[roster::Entry]) {
        for pack in &mut self.packs {
            pack.interest = pack.interest.saturating_sub(1);
            if pack.interest <= 15 || pack.target == pack.pos {
                pack.retarget(tunnels.frontier, &mut self.rolls);
                pack.settle(tunnels);
            }
            if !pack.sets_out(roster, &mut self.rolls) {
                continue;
            }
            if let Some(&next) = tunnels.route(pack.z, pack.pos, pack.target).first() {
                pack.pos = next;
            }
        }
    }

    /// `power` is the strength of the sound for a pack on the given floor.
    pub(super) fn signal(
        &mut self,
        tunnels: &Tunnels,
        source: Submap,
        power: impl Fn(i8) -> Option<u64>,
    ) {
        for pack in &mut self.packs {
            let Some(power) = power(pack.z) else {
                continue;
            };
            let old = pack.target;
            pack.signal(&mut self.rolls, source, power);
            if pack.target != old {
                pack.settle(tunnels);
            }
        }
    }
}
