//! A trip is a normal step out of an edge gate. Only the first trip to
//! a coordinate asks mapgen to build that area. The world owns all changes.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use crt_core::overmap::{Frontier, RegionCoord, RegionKind};
use crt_core::{Catalog, Direction, Map, MapLibrary, Outcome, Point, World, MOVES_PER_TURN};

use super::{Mission, Phase};

pub(crate) const SIDES: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

/// Campaign rules outlive the release that created the save. Upgrading
/// an earlier game must not silently age its supplies or add new ones.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Eq,
    PartialEq,
    Ord,
    PartialOrd,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum CampaignRules {
    Original,
    Provisions,
    Senses,
    Character,
    Crafting,
    Settlement,
    #[default]
    Environment,
}

pub(super) fn stock_provisions(world: &mut World) -> Result<()> {
    let square = world
        .player()
        .neighbor(Direction::North)
        .context("missing shelter food shelf")?;
    ensure!(
        world.can_access_items(square),
        "shelter provisions are unreachable"
    );
    let water = world
        .map()
        .catalog()
        .item_kind("water_clean")
        .context("missing drinking water")?;
    let canteen = world.place_single_by_id(square, "canteen")?;
    world.place_liquid(canteen, water, 6)?;
    world.place_single_by_id(square, "apple")?;
    world.place_single_by_id(square, "crackers")?;
    Ok(())
}

#[derive(Clone)]
pub struct Campaign<'a> {
    pub(crate) rules: CampaignRules,
    pub(crate) hazard: Option<(crt_core::FieldKind, u8)>,
    pub(crate) homestead_report: Option<crate::controls::HomesteadReport>,
    pub(crate) recipes: Option<&'a crt_core::crafting::RecipeCatalog>,
    pub(crate) learned: BTreeSet<String>,
    pub(crate) work_report: Option<crt_core::crafting::WorkReport>,
    pub(crate) craft_report: Option<crt_core::crafting::CraftReport>,
    pub(crate) start_site: Option<crt_core::StartSite>,
    pub(crate) character: Option<std::sync::Arc<crt_core::character::CharacterProfile>>,
    pub(crate) options: Option<crt_core::character::CharacterOptions>,
    pub(crate) ranged_kit: Option<String>,
    pub(crate) calendar: crt_core::Calendar,
    pub(crate) clock_start: super::ClockStart,
    maps: &'a MapLibrary,
    plan: Frontier,
    gates: [Point; 4],
    names: BTreeMap<RegionCoord, String>,
}

impl<'a> Campaign<'a> {
    pub(super) fn new(
        seed: u64,
        maps: &'a MapLibrary,
        valley: &Map,
        clock_start: super::ClockStart,
        rules: CampaignRules,
    ) -> Result<Self> {
        let plan = Frontier::new(seed);
        let mut gates = [Point { x: 0, y: 0 }; 4];
        for (gate, dir) in gates.iter_mut().zip(SIDES) {
            *gate = plan
                .exit(RegionCoord::VALLEY, valley, dir)
                .with_context(|| format!("no valley exit toward {dir:?}"))?;
        }
        Ok(Self {
            rules,
            hazard: None,
            character: None,
            homestead_report: None,
            recipes: None,
            learned: BTreeSet::new(),
            work_report: None,
            craft_report: None,
            start_site: None,
            options: None,
            ranged_kit: None,
            calendar: clock_start.resolve()?,
            clock_start,
            maps,
            plan,
            gates,
            names: BTreeMap::from([(RegionCoord::VALLEY, "valley".to_owned())]),
        })
    }

    fn gate(&self, coord: RegionCoord, map: &Map, direction: Direction) -> Option<Point> {
        if coord == RegionCoord::VALLEY {
            let index = SIDES.iter().position(|&side| side == direction)?;
            return Some(self.gates[index]);
        }
        self.plan.exit(coord, map, direction)
    }

    fn generate(
        &self,
        data: &'a Catalog,
        coord: RegionCoord,
        direction: Direction,
    ) -> Result<(World<'a>, String)> {
        ensure!(
            coord != RegionCoord::VALLEY,
            "the valley must already be loaded"
        );
        let region = self.plan.generate(data, self.maps, coord)?;
        let at = self
            .plan
            .entry(coord, &region.generated.map, direction)
            .context("missing arrival tile")?;
        let world = World::from_frontier(region.generated, region.seed, at)?;
        Ok((world, region.map_id))
    }

    /// Mapgen places the monsters before selecting an entrance. On restore
    /// any entrance gives the same actors. The snapshot supplies the player.
    pub(crate) fn restore_region(&mut self, data: &'a Catalog, id: &str) -> Result<World<'a>> {
        let coord = RegionCoord::from_zone_id(id).context("noncanonical region id")?;
        let (world, name) = self.generate(data, coord, Direction::South)?;
        ensure!(self.names.insert(coord, name).is_none(), "duplicate region");
        Ok(world)
    }

    /// Saved roads may loop. All visits must be reachable from the valley
    /// through a chain of orthogonally adjacent visited maps.
    pub(crate) fn validate(&self) -> Result<()> {
        let mut pending = vec![RegionCoord::VALLEY];
        let mut seen = BTreeSet::from([RegionCoord::VALLEY]);
        while let Some(coord) = pending.pop() {
            for next in SIDES.into_iter().filter_map(|dir| coord.neighbor(dir)) {
                if self.names.contains_key(&next) && seen.insert(next) {
                    pending.push(next);
                }
            }
        }
        ensure!(seen.len() == self.names.len(), "disconnected campaign map");
        Ok(())
    }
}

impl Mission<'_> {
    pub fn character(&self) -> Option<&crt_core::character::CharacterProfile> {
        self.campaign.as_ref()?.character.as_deref()
    }

    pub fn training(&self) -> Option<&crt_core::character::Training> {
        self.world.training()
    }

    pub fn region_coord(&self) -> RegionCoord {
        RegionCoord::from_zone_id(self.world.active_zone()).unwrap_or(RegionCoord::VALLEY)
    }

    pub fn region_kind(&self) -> RegionKind {
        self.campaign
            .as_ref()
            .map_or(RegionKind::Valley, |c| c.plan.kind(self.region_coord()))
    }

    pub fn region_name(&self) -> &str {
        self.campaign
            .as_ref()
            .and_then(|c| c.names.get(&self.region_coord()))
            .map_or("valley", String::as_str)
    }

    pub fn region_exit(&self, dir: Direction) -> Option<Point> {
        self.campaign
            .as_ref()?
            .gate(self.region_coord(), self.world.map(), dir)
    }

    pub fn visited_regions(&self) -> impl Iterator<Item = RegionCoord> + '_ {
        self.campaign.iter().flat_map(|c| c.names.keys().copied())
    }

    pub fn neighbor_kind(&self, dir: Direction) -> Option<RegionKind> {
        Some(
            self.campaign
                .as_ref()?
                .plan
                .kind(self.region_coord().neighbor(dir)?),
        )
    }

    pub fn road(&self, dir: Direction) -> bool {
        self.campaign
            .as_ref()
            .is_some_and(|c| c.plan.road(self.region_coord(), dir))
    }

    pub(crate) fn cross_boundary(&mut self, dir: Direction) -> Result<()> {
        ensure!(
            !self.phase.finished() && self.region_exit(dir) == Some(self.world.player()),
            "stand on an exit to leave the map"
        );
        ensure!(
            self.world.active_explosives().is_empty(),
            "wait for the active explosive"
        );
        let coord = self
            .region_coord()
            .neighbor(dir)
            .context("invalid region direction")?;
        let campaign = self.campaign.as_mut().context("not a campaign")?;
        let id = coord.zone_id();
        let mut name = None;
        let (arrival, fresh) = if let Some(map) = self.world.zone_map(&id) {
            let side = SIDES
                .iter()
                .position(|&d| d == dir)
                .context("invalid region direction")?;
            let at = campaign
                .gate(coord, map, SIDES[(side + 2) % 4])
                .context("missing return gate")?;
            (at, None)
        } else {
            ensure!(campaign.names.len() < 4096, "visited region limit reached");
            let (world, map_id) = campaign.generate(self.world.map().catalog(), coord, dir)?;
            name = Some(map_id);
            (world.player(), Some(world))
        };
        let before = self.world.elapsed_moves();
        let cost = self.world.elapsed_cost(MOVES_PER_TURN);
        self.world.enter_zone_at(&id, fresh, arrival)?;
        if let Some(name) = name {
            campaign.names.insert(coord, name);
        }
        self.clear_work_reports();
        self.world.advance_time(cost)?;
        self.last = Some((Outcome::Moved, self.world.elapsed_moves() - before));
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        Ok(())
    }
}
