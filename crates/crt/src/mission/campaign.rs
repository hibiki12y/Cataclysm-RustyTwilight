//! A trip is a normal step out of an edge gate. Only the first trip to
//! a coordinate asks mapgen to build that area. The world owns all changes.

mod tunnels;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use crt_core::overmap::{
    Frontier, LevelCoord, RegionCoord, RegionKind, SiteStairs, SiteStart, Vertical,
};
use crt_core::{Catalog, Cell, Direction, Map, MapLibrary, Outcome, Point, World, MOVES_PER_TURN};

use super::{Mission, Phase};
use crt_core::overmap::Building;

pub(crate) const SIDES: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

/// Campaign rules outlive the release that created the save. Upgrading
/// an earlier game must not silently age its supplies or add new ones.
#[derive(
    Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum CampaignRules {
    Original,
    Provisions,
    Senses,
    Character,
    Crafting,
    Settlement,
    Environment,
    Levels,
    Community,
    Mobility,
    Vehicles,
    Tactics,
    Powers,
    Graphics,
    Compatibility,
    Missions,
    Title,
    Scripts,
    Spellcraft,
    Assembly,
    Surgery,
    Actions,
    ScriptActions,
    Objectives,
    AdvancedTactics,
    Neighborhood,
    Heritage,
    LayeredLabs,
    LuaDevices,
    Mutagenics,
    ActiveMutations,
    CombatEffects,
    Purification,
    WeaponAttacks,
    NativeConditions,
    NativeFloors,
    Arcana,
    Isometric,
    Traps,
    Radiation,
    Implants,
    NativeActors,
    Hordes,
    NativeMissions,
    SpellEffects,
    PowerNetworks,
    Thermoregulation,
    VehicleHazards,
    NativeInventory,
    MartialTechniques,
    LinkedDevices,
    RpgProgression,
    TrapDeployment,
    MartialSelection,
    HazardFields,
    TrapEffects,
    RpgTraits,
    RpgTraitSelection,
    TeleporterControls,
    FoodTemperature,
    RpgScaling,
    WaterSources,
    RepairOutcomes,
    WebFields,
    ImportedEffects,
    VehicleRefrigeration,
    TailoringAdjustments,
    ShieldBlocks,
    ResidentWebs,
    CompartmentCooling,
    GarmentSizing,
    IngredientAge,
    CorpseDecay,
    GunMods,
    DiseaseProgression,
    MissionEvents,
    MartialConditions,
    AnimalMounts,
    MissionRewards,
    AdvancedGunMods,
    NativeModifiers,
    Parasites,
    TechniqueChecks,
    AnimalCare,
    MissionSites,
    EffectSymptoms,
    BurstFire,
    MissionEncounters,
    MountedTravel,
    GunReliability,
    MissionTerminals,
    GunMaintenance,
    OfficeTower,
    RanchProspectus,
    SupplyDrop,
    Necropolis,
    LabRoutes,
    HospitalBlood,
    RobofacConvoy,
    Photonics,
    Anomaly,
    GunWear,
    DialogueModifiers,
    StairGuide,
    LabRooms,
    NativeProgress,
    RanchWinch,
    HubElevator,
    NativeTargets,
    NativeTravel,
    NativeFollowups,
    NativeTransport,
    MissionChains,
    NativeRecords,
    NativeBoarding,
    GiverRoutes,
    NativeProvision,
    MissionPayment,
    MissionDialogue,
    NativeMissionWorld,
    BackBay,
    MissionStanding,
    TeacherSkills,
    CampUpgrades,
    MissionTraining,
    FarmWorksites,
    LumbermillWorksites,
    RanchWorks,
    SolarArray,
    StyleTraining,
    ScriptedRewards,
    RoofPermission,
    CompanionRewards,
    NativeTraining,
    SkillRecovery,
    PaidTraining,
    MissionStartSites,
    NativeSpeed,
    MissionIdentities,
    ResumedTuition,
    DavePermissionOffer,
    SpellTraining,
    BookSpellClasses,
    NativeSpellStudy,
    NativeSpellPractice,
    BookPractice,
    FungalInfection,
    VehicleCables,
    TankLiquids,
    MissionClaims,
    NativeTracker,
    NativeHorde,
    NativeAnimals,
    NativePacks,
    NativeCity,
    NativeDogs,
    NativeCarriers,
    NativeEvolution,
    NativeCages,
    NativeCatCapture,
    NativeAnimalFollowers,
    NativePetLeashes,
    NativePetOrders,
    NativePetBags,
    NativePetStorage,
    NativePetStairs,
    NativePetArmor,
    NativePetFeeding,
    NativePetPlay,
    NativePetTraining,
    NativeMountFear,
    NativeMountStairs,
    NativePetStash,
    NativePetStashActivity,
    NativeMountedCombat,
    NativePetPush,
    NativeCompanions,
    NativeCompanionActions,
    NativeRobotControls,
    NativeRobotItems,
    MonsterGuns,
    RobotPulses,
    DeathEffects,
    DeathSpawns,
    DeathBlasts,
    /// Every release after 0.206.0. The variants above stay as they are and
    /// need no addition, because the wave number separates the later rules.
    Wave(crt_core::Wave),
}

#[cfg(test)]
#[path = "../../tests/common/pinned.rs"]
mod pinned;

impl CampaignRules {
    /// The rules that `release` gave to a new campaign, if it has a wave.
    pub fn of_release(release: &str) -> Option<Self> {
        crt_core::Wave::of_release(release).map(Self::Wave)
    }

    /// The rules of the fixed key scripts of the tests.
    #[cfg(test)]
    pub fn pinned() -> Self {
        Self::of_release(pinned::PINNED_RELEASE).unwrap()
    }

    /// The wave of a campaign started after 0.206.0.
    pub fn wave(self) -> Option<crt_core::Wave> {
        match self {
            Self::Wave(wave) => Some(wave),
            _ => None,
        }
    }
}

impl Default for CampaignRules {
    fn default() -> Self {
        Self::Wave(crt_core::Wave::CURRENT)
    }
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
    /// The chapter of the tutorial. A real campaign has none.
    pub(crate) tutorial: Option<&'static super::tutorial::Chapter>,
    pub(crate) rules: CampaignRules,
    pub(crate) powers: super::PowerOptions,
    pub(crate) powers_report: Option<crate::controls::PowersReport>,
    pub(crate) tactics_report: Option<crate::controls::TacticsReport>,
    pub(crate) hazard: Option<(crt_core::FieldKind, u8)>,
    pub(crate) vehicle_report: Option<crate::controls::VehicleFeedback>,
    pub(crate) quest_giver: Option<String>,
    pub(crate) quest_id: Option<String>,
    pub(crate) field_route: BTreeMap<RegionCoord, std::sync::Arc<Building<'a>>>,
    pub(crate) quest_site: Option<std::sync::Arc<Building<'a>>>,
    pub(crate) community_report: Option<crate::controls::CommunityReport>,
    pub(crate) cat_report: Option<crt_core::community::CatReport>,
    pub(crate) homestead_report: Option<crate::controls::HomesteadReport>,
    pub(crate) recipes: Option<&'a crt_core::crafting::RecipeCatalog>,
    pub(crate) learned: BTreeSet<String>,
    pub(crate) work_report: Option<crt_core::crafting::WorkReport>,
    pub(crate) craft_report: Option<crt_core::crafting::CraftReport>,
    pub(crate) start_site: Option<SiteStart<'a>>,
    /// Regenerate a safe landing on the selected floor before adding companions.
    pub(crate) protect_start: bool,
    /// Excess profession equipment travels only as far as the starting floor.
    pub(super) starting_gear: Vec<u64>,
    /// What a packed start left on the ground for want of room. The first
    /// message names it.
    pub(super) tumbled: Vec<u64>,
    /// The original pairs stay fixed when a gun is drawn or dropped.
    pub(crate) starting_holsters: Vec<(u64, u64)>,
    /// Loading a spare into a gun does not change the original pouch pairs.
    pub(crate) starting_pouches: Vec<(u64, u64)>,
    /// Switching on a device or replacing its cell keeps this original pair.
    pub(crate) starting_cells: Vec<(u64, u64)>,
    /// The issued load stays the same after firing or reloading.
    pub(crate) capped_loads: Vec<(u64, u16)>,
    pub(crate) building: Option<std::sync::Arc<Building<'a>>>,
    pub(crate) character: Option<std::sync::Arc<crt_core::character::CharacterProfile>>,
    pub(crate) options: Option<crt_core::character::CharacterOptions>,
    /// The profession started with everything inside that BN puts there.
    pub(crate) packed_start: bool,
    pub(crate) ranged_kit: Option<String>,
    pub(crate) calendar: crt_core::Calendar,
    pub(crate) clock_start: super::ClockStart,
    pub(super) maps: &'a MapLibrary,
    plan: Frontier,
    pub(crate) frontier_spawns: bool,
    /// The start was dressed before garments could share a layer.
    pub(crate) single_layers: bool,
    gates: [Point; 4],
    /// Uses absolute native areas for travel and restore, including new scenarios.
    pub(super) imported: bool,
    pub(crate) scenario_world: bool,
    names: BTreeMap<RegionCoord, String>,
}

impl<'a> Campaign<'a> {
    pub(super) fn new(
        plan: Frontier,
        maps: &'a MapLibrary,
        valley: &Map,
        (clock_start, calendar): (super::ClockStart, crt_core::Calendar),
        rules: CampaignRules,
        imported: bool,
    ) -> Result<Self> {
        let plan = plan.with_wave(rules.wave());
        let mut gates = [Point { x: 0, y: 0 }; 4];
        if !imported {
            for (gate, dir) in gates.iter_mut().zip(SIDES) {
                *gate = plan
                    .exit(RegionCoord::VALLEY, valley, dir)
                    .with_context(|| format!("no valley exit toward {dir:?}"))?;
            }
        }
        Ok(Self {
            tutorial: None,
            imported,
            scenario_world: false,
            rules,
            hazard: None,
            character: None,
            packed_start: false,
            quest_giver: None,
            quest_id: None,
            field_route: BTreeMap::new(),
            quest_site: None,
            community_report: None,
            cat_report: None,
            vehicle_report: None,
            homestead_report: None,
            powers: Default::default(),
            powers_report: None,
            tactics_report: None,
            recipes: None,
            learned: BTreeSet::new(),
            work_report: None,
            craft_report: None,
            start_site: None,
            protect_start: false,
            starting_gear: Vec::new(),
            tumbled: Vec::new(),
            starting_holsters: Vec::new(),
            starting_pouches: Vec::new(),
            starting_cells: Vec::new(),
            capped_loads: Vec::new(),
            building: None,
            options: None,
            ranged_kit: None,
            calendar,
            clock_start,
            maps,
            plan,
            frontier_spawns: plan.frontier_spawns(),
            single_layers: false,
            gates,
            names: BTreeMap::from([(
                RegionCoord::VALLEY,
                if imported { "bn_world" } else { "valley" }.to_owned(),
            )]),
        })
    }

    pub(crate) fn starts_away(&self) -> bool {
        self.stairs().is_some() || self.building.is_some()
    }

    pub(super) fn building_at(&self, at: RegionCoord) -> Option<&Building<'a>> {
        self.building
            .as_deref()
            .or(self.quest_site.as_deref())
            .filter(|_| at == Building::REGION)
            .or_else(|| self.field_route.get(&at).map(AsRef::as_ref))
    }

    pub(crate) fn stairs(&self) -> Option<&SiteStairs> {
        self.start_site.as_ref()?.stairs.as_ref()
    }

    /// Whether a new section can stand in this region: nobody is there and
    /// the way from the west reaches it.
    pub(crate) fn can_place(
        &mut self,
        at: RegionCoord,
        building: std::sync::Arc<Building<'a>>,
    ) -> bool {
        if self.names.contains_key(&at) || self.building_at(at).is_some() {
            return false;
        }
        let Some(west) = at.neighbor(Direction::West) else {
            return false;
        };
        self.field_route.insert(at, building);
        let open = self.connected(west, Direction::East) == Some(at);
        self.field_route.remove(&at);
        open
    }

    fn connected(&self, coord: RegionCoord, dir: Direction) -> Option<RegionCoord> {
        if self.imported {
            return None;
        }
        let i = SIDES.iter().position(|&d| d == dir)?;
        let next = self.plan.neighbor(coord, dir)?;
        if let Some(building) = self.building_at(coord) {
            building.gate(dir)?;
        }
        if let Some(building) = self.building_at(next) {
            building.gate(SIDES[(i + 2) % 4])?;
        }
        Some(next)
    }

    fn gate(&self, coord: RegionCoord, map: &Map, direction: Direction) -> Option<Point> {
        self.connected(coord, direction)?;
        if let Some(building) = self.building_at(coord) {
            return building.gate(direction);
        }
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
        if let Some(building) = self.building_at(coord) {
            return Ok((building.fresh(0)?, building.id.clone()));
        }
        let region = self.plan.generate(data, self.maps, coord)?;
        let at = self
            .plan
            .entry(coord, &region.generated.map, direction)
            .context("missing arrival tile")?;
        let world = World::from_frontier(region.generated, region.seed, at)?;
        Ok((world, region.map_id))
    }

    /// Build a frontier region without knowing which edge the survivor first
    /// crossed, trying every open cardinal entrance before falling back to a
    /// passable tile so river bridgeheads restore regardless of orientation.
    fn generate_for_restore(
        &self,
        data: &'a Catalog,
        coord: RegionCoord,
    ) -> Result<(World<'a>, String)> {
        ensure!(
            coord != RegionCoord::VALLEY,
            "the valley must already be loaded"
        );
        if let Some(building) = self.building_at(coord) {
            return Ok((building.fresh(0)?, building.id.clone()));
        }
        let region = self.plan.generate(data, self.maps, coord)?;
        let at = [
            Direction::South,
            Direction::North,
            Direction::East,
            Direction::West,
        ]
        .into_iter()
        .find_map(|dir| self.plan.entry(coord, &region.generated.map, dir))
        .or_else(|| {
            let map = &region.generated.map;
            let spawned: BTreeSet<Point> =
                region.generated.spawns.iter().map(|s| s.position).collect();
            let mut fallback = None;
            for y in 0..map.height() {
                for x in 0..map.width() {
                    let p = Point { x, y };
                    if map.standing_cost(p).is_some() {
                        if !spawned.contains(&p) {
                            return Some(p);
                        }
                        fallback.get_or_insert(p);
                    }
                }
            }
            fallback
        })
        .context("missing arrival tile")?;
        let world = World::from_frontier(region.generated, region.seed, at)?;
        Ok((world, region.map_id))
    }

    /// Whether this campaign uses the native BN area graph.
    pub(crate) fn is_imported(&self) -> bool {
        self.imported
    }

    /// Pure half of [`Self::restore_region`] suitable for parallel mapgen.
    pub(crate) fn prepare_restore_region(
        &self,
        data: &'a Catalog,
        id: &str,
    ) -> Result<(World<'a>, Option<(RegionCoord, String)>)> {
        if let Some(seed) = crt_core::pocket_zone_seed(id) {
            return crt_core::build_pocket_map(data, "t_pd_border", seed).map(|w| (w, None));
        }
        ensure!(!self.imported, "BN neighborhood has no generated regions");
        if self.rules >= CampaignRules::Levels {
            if let Some(stairs) = self.stairs().filter(|s| {
                self.rules >= CampaignRules::LayeredLabs
                    && s.is_lab()
                    && SiteStairs::lab_depth(id).is_some()
            }) {
                return stairs
                    .generate_lab_floor(data, self.maps, id)
                    .map(|w| (w, None));
            }
            if id == SiteStairs::ZONE {
                return self
                    .stairs()
                    .context("unexpected lower starting area")?
                    .generate(data, self.maps)
                    .map(|w| (w, None));
            }
            let level = LevelCoord::from_zone_id(id).context("invalid campaign zone")?;
            ensure!(
                self.plan.allows_region(level.region),
                "outside the starting overmap"
            );
            if level.z != 0 {
                if let Some(building) = self.building_at(level.region) {
                    return building.fresh(level.z).map(|w| (w, None));
                }
                return Ok((
                    self.plan.generate_level(data, self.maps, level)?.world,
                    None,
                ));
            }
        }
        let coord = RegionCoord::from_zone_id(id).context("noncanonical region id")?;
        ensure!(
            self.plan.allows_region(coord),
            "outside the starting overmap"
        );
        let (world, name) = self.generate_for_restore(data, coord)?;
        Ok((world, Some((coord, name))))
    }

    /// Commit a region built by [`Self::prepare_restore_region`].
    pub(crate) fn commit_restore_region(
        &mut self,
        prepared: (World<'a>, Option<(RegionCoord, String)>),
    ) -> Result<World<'a>> {
        let (world, name) = prepared;
        if let Some((coord, name)) = name {
            ensure!(self.names.insert(coord, name).is_none(), "duplicate region");
        }
        Ok(world)
    }

    /// Mapgen places the monsters before selecting an entrance. On restore
    /// any entrance gives the same actors. The snapshot supplies the player.
    pub(crate) fn restore_region(&mut self, data: &'a Catalog, id: &str) -> Result<World<'a>> {
        let prepared = self.prepare_restore_region(data, id)?;
        self.commit_restore_region(prepared)
    }

    /// Saved roads may loop. All visited surface maps and tunnel floors must be
    /// reachable from the valley through real horizontal edges and vertical portals.
    pub(crate) fn validate(&self, below: &BTreeSet<LevelCoord>) -> Result<()> {
        ensure!(
            self.building.is_none() || self.names.contains_key(&Building::REGION),
            "missing starting building"
        );
        let start = LevelCoord::surface(RegionCoord::VALLEY);
        let mut pending = vec![start];
        let mut seen = BTreeSet::from([start]);
        while let Some(at) = pending.pop() {
            if at.z == 0 {
                for next in SIDES
                    .into_iter()
                    .filter_map(|dir| self.connected(at.region, dir))
                {
                    let target = LevelCoord::surface(next);
                    if self.names.contains_key(&next) && seen.insert(target) {
                        pending.push(target);
                    }
                }
                let down = LevelCoord {
                    region: at.region,
                    z: -1,
                };
                if below.contains(&down)
                    && matches!(
                        self.tunnel(down),
                        Some(
                            crt_core::overmap::Tunnel::Sewer { manhole: true, .. }
                                | crt_core::overmap::Tunnel::Cavern { up: true, .. }
                        )
                    )
                    && seen.insert(down)
                {
                    pending.push(down);
                }
                continue;
            }
            let Some(here) = self.tunnel(at) else {
                continue;
            };
            for (side, dir) in SIDES.into_iter().enumerate() {
                if !here.sides()[side] {
                    continue;
                }
                let Some(next_region) = at.region.neighbor(dir) else {
                    continue;
                };
                let next = LevelCoord {
                    region: next_region,
                    z: at.z,
                };
                if !below.contains(&next) {
                    continue;
                }
                let joined = self.tunnel(next).is_some_and(|there| {
                    std::mem::discriminant(&here) == std::mem::discriminant(&there)
                        && there.sides()[(side + 2) % 4]
                });
                if joined && seen.insert(next) {
                    pending.push(next);
                }
            }
            if at.z == -1 {
                let surface = LevelCoord::surface(at.region);
                if self.names.contains_key(&at.region)
                    && matches!(
                        here,
                        crt_core::overmap::Tunnel::Sewer { manhole: true, .. }
                            | crt_core::overmap::Tunnel::Cavern { up: true, .. }
                    )
                    && seen.insert(surface)
                {
                    pending.push(surface);
                }
            } else {
                let up = LevelCoord { z: at.z + 1, ..at };
                if below.contains(&up)
                    && matches!(
                        (here, self.tunnel(up)),
                        (
                            crt_core::overmap::Tunnel::Subway { stairs: true, .. },
                            Some(crt_core::overmap::Tunnel::Sewer { station: true, .. })
                        ) | (
                            crt_core::overmap::Tunnel::Cavern { up: true, .. },
                            Some(crt_core::overmap::Tunnel::Cavern { down: true, .. })
                        )
                    )
                    && seen.insert(up)
                {
                    pending.push(up);
                }
            }
            let down = LevelCoord { z: at.z - 1, ..at };
            if below.contains(&down)
                && matches!(
                    (here, self.tunnel(down)),
                    (
                        crt_core::overmap::Tunnel::Sewer { station: true, .. },
                        Some(crt_core::overmap::Tunnel::Subway { stairs: true, .. })
                    ) | (
                        crt_core::overmap::Tunnel::Cavern { down: true, .. },
                        Some(crt_core::overmap::Tunnel::Cavern { up: true, .. })
                    )
                )
                && seen.insert(down)
            {
                pending.push(down);
            }
        }
        ensure!(
            self.names
                .keys()
                .all(|coord| seen.contains(&LevelCoord::surface(*coord))),
            "disconnected campaign map"
        );
        ensure!(
            below.iter().all(|coord| seen.contains(coord)),
            "disconnected tunnel floor"
        );
        Ok(())
    }
}

impl Mission<'_> {
    pub(crate) fn activate_start(&mut self) -> Result<()> {
        let Some(c) = &mut self.campaign else {
            return Ok(());
        };
        if let Some(building) = &c.building {
            if let Some(start) = &c.start_site {
                if start.building.is_some() {
                    start.activate(&mut self.world, c.maps)?;
                } else {
                    building.activate_shaft(&mut self.world)?;
                }
            } else {
                let gate = building
                    .gate(Direction::West)
                    .context("no western entrance")?;
                self.world.place_in_zone(
                    &Building::REGION.zone_id(),
                    Some(building.fresh(0)?),
                    gate,
                )?;
            }
            c.names.insert(Building::REGION, building.id.clone());
        } else if let Some(start) = c.start_site.as_ref().filter(|s| s.stairs.is_some()) {
            start.activate(&mut self.world, c.maps)?;
        } else {
            return Ok(());
        }
        let hazard = c.hazard;
        let named_start = c.options.as_ref().is_some_and(|o| o.map_start);
        if c.protect_start {
            self.world.clear_starting_monsters(self.world.player())?;
        }
        self.world.unpack_starting_gear(&c.starting_gear)?;
        c.starting_gear.clear();
        self.populate_residents()?;
        if named_start {
            self.world
                .bring_starting_companions(self.seed().context("missing world seed")?)?;
        }
        if let Some((kind, level)) = hazard {
            self.world.add_field(self.world.player(), kind, level)?;
        }
        self.world.finish_start_observation()
    }

    /// Permanent construction must not sever the only link to a parked floor
    /// or replace an arrival square with an impassable obstacle.
    pub(crate) fn check_passages(&self, next: &World, p: Point) -> Result<()> {
        let old = self.world.map().at(p).context("missing site")?;
        let new = next.map().at(p).context("missing result")?;
        self.check_stairs(old, new)?;
        self.check_access(next.map().standing_cost(p).is_some(), new, p)
    }

    pub(crate) fn check_stairs(&self, old: Cell<'_>, new: Cell<'_>) -> Result<()> {
        for dir in [Vertical::Down, Vertical::Up] {
            ensure!(
                !dir.available(old) || dir.available(new),
                "work would block the stairs"
            );
        }
        Ok(())
    }

    /// The entrances and the landing of the active floor after the work.
    pub(crate) fn check_access(&self, passable: bool, new: Cell<'_>, p: Point) -> Result<()> {
        if SIDES.into_iter().any(|d| self.region_exit(d) == Some(p)) {
            ensure!(passable, "work would block the entrance");
        }
        if let Some(stairs) = self.campaign.as_ref().and_then(Campaign::stairs) {
            if self.world.active_zone() == "valley" && p == stairs.down {
                ensure!(
                    stairs.surface_landing(new),
                    "work would block the lower floor"
                );
            }
        }
        Ok(())
    }

    /// Whether a step to `dir` would leave held furniture on a passage that
    /// the earlier campaigns need, or on another floor of theirs, where nobody
    /// looks after the passages. BN lets it stand anywhere.
    pub(crate) fn furniture_would_block(&self, dir: Direction) -> bool {
        let free = self.scenario_world() || self.imported_world() && self.world.drags_far();
        if self.campaign.is_none() || free {
            return false;
        }
        if self.world.moves_furniture_out(dir) {
            return true;
        }
        let Some((to, furniture)) = self.world.furniture_destination(dir) else {
            return false;
        };
        self.world.map().at(to).is_some_and(|mut cell| {
            cell.furniture = Some(furniture);
            self.check_access(cell.move_cost().is_some(), cell, to)
                .is_err()
        })
    }

    /// Whether held furniture, or the survivor who leads it, comes to the
    /// border of the area with this step. BN has one map for all of it.
    pub(crate) fn furniture_meets_border(&self, dir: Direction) -> bool {
        let joined = self.scenario_world() || self.imported_world();
        joined && self.world.furniture_meets_border(dir)
    }

    /// A copy of the game with the ground beyond that border.
    pub(crate) fn with_drawn_way(&self, dir: Direction) -> Self {
        let mut next = self.clone();
        if let Some(campaign) = &next.campaign {
            next.world.draw_furniture_way(campaign.maps, dir);
        }
        next
    }

    /// Take the step in this copy of `game`. Only a step that takes time
    /// becomes a record, so without one the ground stays undrawn.
    pub(crate) fn lead_furniture(mut self, game: &mut Self, dir: Direction) -> Outcome {
        let before = self.world.elapsed_moves();
        let zone = self.world.active_zone().to_owned();
        let outcome = self.world.apply(crt_core::Action::Step(dir));
        let settled = self.world.active_zone() == zone || self.populate_residents().is_ok();
        if self.world.elapsed_moves() == before || !settled {
            return Outcome::Blocked;
        }
        *game = self;
        outcome
    }

    pub fn one_way_ascent(&self) -> bool {
        self.campaign
            .as_ref()
            .and_then(Campaign::stairs)
            .is_some_and(|s| s.ascent_only && s.matches_vertical(&self.world, Vertical::Up))
    }

    pub(crate) fn stair_guide_enabled(&self) -> bool {
        !self.scenario_world()
            && self.world.elevation() != 0
            && self
                .campaign
                .as_ref()
                .is_some_and(|c| c.rules >= crate::mission::CampaignRules::StairGuide)
    }

    /// The areas of an imported world that were drawn during play.
    pub(crate) fn redraw_native_areas(&mut self, saved: &crt_core::WorldSnapshot) -> Result<()> {
        match self.campaign.as_ref().filter(|c| c.imported) {
            Some(c) => self.world.redraw_native_areas(saved, c.maps),
            None => Ok(()),
        }
    }

    pub fn levels_enabled(&self) -> bool {
        self.campaign
            .as_ref()
            .is_some_and(|c| c.rules >= CampaignRules::Levels)
    }

    pub fn can_travel_vertical(&self, dir: Vertical) -> bool {
        let Some(c) = &self.campaign else {
            return false;
        };
        if let Some(stairs) = self.world.vehicle_stairs(dir) {
            return stairs.is_ok()
                && !self.phase.finished()
                && self.world.active_explosives().is_empty();
        }
        if c.imported {
            return c.rules >= CampaignRules::NativeFloors
                && !self.phase.finished()
                && (self.world.can_travel_native(dir) || self.world.can_draw_native_floor(dir));
        }
        if !self.levels_enabled()
            || self.world.boarded_vehicle().is_some()
            || self.phase.finished()
            || !self.world.active_explosives().is_empty()
        {
            return false;
        }
        self.world.joined_stairs(dir).is_some() || self.authored_stairs(dir)
    }

    /// Whether a route that the campaign or its maps describe goes this way.
    fn authored_stairs(&self, dir: Vertical) -> bool {
        let Some(c) = &self.campaign else {
            return false;
        };
        if c.stairs().is_some_and(|s| {
            s.matches_vertical(&self.world, dir) || s.matches_lab(&self.world, dir)
        }) {
            return self
                .world
                .map()
                .at(self.world.player())
                .is_some_and(|cell| dir.available(cell));
        }
        let Some(at) = self.world.level_coord() else {
            return false;
        };
        if let Some(building) = c.building_at(at.region) {
            return building.can_travel(&self.world, dir);
        }
        if !self.world.can_travel_vertical(dir) {
            return false;
        }
        if at == LevelCoord::surface(RegionCoord::VALLEY) {
            return self
                .valley
                .as_ref()
                .and_then(|v| v.region.vertical_access(dir))
                == Some(self.world.player());
        }
        at.neighbor(dir)
            .is_some_and(|to| to.z == 0 || self.floor_name(to).is_some())
    }

    fn floor_name(&self, coord: LevelCoord) -> Option<&str> {
        let c = self.campaign.as_ref()?;
        if self.world.is_bare_floor(&coord.zone_id()) {
            return c.names.get(&coord.region).map(String::as_str);
        }
        if let Some(tunnel) = c.tunnel(coord) {
            return Some(tunnel.name());
        }
        if let Some(building) = c.building_at(coord.region) {
            return building.sections(coord.z).map(|_| building.id.as_str());
        }
        let surface = c.names.get(&coord.region)?;
        if coord.z == 0 {
            return Some(surface);
        }
        let base = if coord.region == RegionCoord::VALLEY {
            if coord.z < 0 {
                "shelter"
            } else {
                "radio_tower_1"
            }
        } else {
            surface.as_str()
        };
        c.maps.level_id(base, coord.z)
    }

    pub(crate) fn stair_push_plan(&self, dir: Vertical) -> Option<crt_core::NativeStairPush> {
        if self.phase.finished() || !self.campaign.as_ref()?.imported {
            return None;
        }
        self.world.native_stair_push(dir)
    }

    /// Draw an unvisited destination floor when needed so an offset landing
    /// occupied by a hostile offers Push past on the first attempt (`#468`).
    pub(crate) fn prepare_stair_push(
        &mut self,
        dir: Vertical,
    ) -> Option<crt_core::NativeStairPush> {
        if let Some(plan) = self.stair_push_plan(dir) {
            return Some(plan);
        }
        if self.phase.finished()
            || self.fuse_holds_stairs(dir)
            || self.world.mount_stair_block(dir).is_some()
            || !self.world.can_prepare_stair_push(dir)
        {
            return None;
        }
        let mut next = self.clone();
        let c = next.campaign.as_ref()?;
        next.world.draw_native_floor(c.maps, dir).ok()?;
        let plan = next.world.native_stair_push(dir)?;
        *self = next;
        Some(plan)
    }

    pub(crate) fn confirm_stair_push(
        &mut self,
        dir: Vertical,
        plan: &crt_core::NativeStairPush,
    ) -> Result<()> {
        ensure!(
            !self.phase.finished() && self.campaign.as_ref().is_some_and(|c| c.imported),
            "no active imported campaign"
        );
        let mut next = self.clone();
        let before = self.world.elapsed_moves();
        next.world.confirm_native_stair_push(dir, plan)?;
        next.finish_floor_change(before)?;
        *self = next;
        Ok(())
    }

    /// Draw an unvisited destination floor when needed so an unpaired ladder or
    /// stair with a walkable landing asks about one-way travel (`#477`).
    pub(crate) fn prepare_one_way_stair(&mut self, dir: Vertical) -> Option<[i32; 3]> {
        if self.phase.finished()
            || !self.campaign.as_ref()?.imported
            || self.fuse_holds_stairs(dir)
            || self.world.mount_stair_block(dir).is_some()
        {
            return None;
        }
        if let Some(to) = self.world.native_one_way_stair(dir) {
            return Some(to);
        }
        if !self.world.can_prepare_one_way_stair(dir) {
            return None;
        }
        let mut next = self.clone();
        let c = next.campaign.as_ref()?;
        next.world.draw_native_floor(c.maps, dir).ok()?;
        let to = next.world.native_one_way_stair(dir)?;
        *self = next;
        Some(to)
    }

    pub(crate) fn confirm_one_way_stair(&mut self, dir: Vertical, to: [i32; 3]) -> Result<()> {
        ensure!(
            !self.phase.finished() && self.campaign.as_ref().is_some_and(|c| c.imported),
            "no active imported campaign"
        );
        let mut next = self.clone();
        let before = self.world.elapsed_moves();
        next.world.confirm_native_one_way_stair(dir, to)?;
        next.finish_floor_change(before)?;
        *self = next;
        Ok(())
    }

    /// The stairs are under the survivor, but a fuse burns on this floor.
    pub(crate) fn fuse_holds_stairs(&self, dir: Vertical) -> bool {
        let world = &self.world;
        let here = world.map().at(world.player());
        !world.active_explosives().is_empty()
            && (here.is_some_and(|cell| dir.available(cell)) || world.vehicle_stairs(dir).is_some())
    }

    pub fn travel_vertical(&mut self, dir: Vertical) -> Result<()> {
        if let Some(block) = self.world.mount_stair_block(dir) {
            anyhow::bail!(match block {
                crt_core::MountStairBlock::Stairs => "dismount before using these stairs",
                crt_core::MountStairBlock::Ladder => "dismount before using this ladder",
            });
        }
        ensure!(
            !self.fuse_holds_stairs(dir),
            "wait for the active explosive"
        );
        ensure!(
            self.can_travel_vertical(dir),
            "no accessible stairs in that direction"
        );
        let mut next = self.clone();
        next.change_floor(dir)?;
        *self = next;
        Ok(())
    }

    fn change_floor(&mut self, dir: Vertical) -> Result<()> {
        let c = self.campaign.as_ref().context("no campaign")?;
        let before = self.world.elapsed_moves();
        // Stairs that the work made join two floors that no authored route
        // knows of, or lead to a floor that no map describes.
        let made = self.world.joined_stairs(dir).is_some_and(|to| {
            self.world.is_bare_floor(&to)
                || self.world.is_bare_floor(self.world.active_zone())
                || !self.authored_stairs(dir)
        });
        if let Some(_stairs) = self.world.vehicle_stairs(dir) {
            self.climb_vehicle(dir)?;
        } else if c.imported {
            self.world.draw_native_floor(c.maps, dir)?;
            self.world.travel_native(dir)?;
        } else if made {
            self.world.climb_joined_stairs(dir)?;
        } else if let Some(stairs) = c.stairs().filter(|s| s.matches_vertical(&self.world, dir)) {
            stairs.travel(&mut self.world)?;
        } else if let Some(stairs) = c.stairs().filter(|s| s.matches_lab(&self.world, dir)) {
            stairs.travel_lab(&mut self.world, c.maps, dir)?;
        } else if let Some(building) = c.building_at(self.region_coord()) {
            building.travel(&mut self.world, dir)?;
        } else {
            c.plan.travel_vertical(&mut self.world, c.maps, dir)?;
            self.name_surface()?;
        }
        self.finish_floor_change(before)
    }

    /// Go to the next deck of the vehicle. A map can describe the floor on
    /// which that deck lies.
    fn climb_vehicle(&mut self, dir: Vertical) -> Result<()> {
        let c = self.campaign.as_ref().context("no campaign")?;
        let described = self
            .world
            .described_deck_floor()
            .filter(|_| dir == Vertical::Up);
        let fresh = match described {
            None => None,
            Some(at) if at.region == RegionCoord::VALLEY => {
                anyhow::bail!("the floor of the upper deck cannot be visited")
            }
            Some(at) => Some(match c.building_at(at.region) {
                Some(building) => building.unvisited(&mut self.world, at.z)?,
                None => {
                    let data = self.world.map().catalog();
                    c.plan.generate_level(data, c.maps, at)?.world
                }
            }),
        };
        self.world.climb_vehicle(dir, Some(c.maps), fresh)
    }

    /// The floors on the panel of the lift whose controls are at `at`.
    pub(crate) fn lift_floors(&self, at: Point) -> Vec<crt_core::LiftFloor> {
        match self.campaign.as_ref().filter(|c| c.imported) {
            Some(c) if !self.phase.finished() => self.world.lift_floors(c.maps, at),
            _ => Vec::new(),
        }
    }

    pub(crate) fn prepare_srcf_elevator(&mut self) -> Result<()> {
        if let Some(c) = self.campaign.as_ref().filter(|c| c.imported) {
            if !self.phase.finished() {
                self.world.prepare_srcf_elevator(c.maps)?;
            }
        }
        Ok(())
    }

    pub(crate) fn prepare_ledge_below(&mut self, at: Point) -> Result<()> {
        if let Some(c) = self.campaign.as_ref().filter(|c| c.imported) {
            if !self.phase.finished() {
                self.world.prepare_ledge_below(c.maps, at)?;
            }
        }
        Ok(())
    }

    pub(crate) fn ride_lift(&mut self, z: i8) -> Result<()> {
        ensure!(!self.phase.finished(), "the game is over");
        let mut next = self.clone();
        let before = self.world.elapsed_moves();
        let c = next.campaign.as_ref().context("no campaign")?;
        next.world.ride_lift(c.maps, z)?;
        next.finish_floor_change(before)?;
        *self = next;
        Ok(())
    }

    fn finish_floor_change(&mut self, before: u64) -> Result<()> {
        self.populate_residents()?;
        self.clear_work_reports();
        self.drain_mapgen_notices();
        self.last = Some((Outcome::Moved, self.world.elapsed_moves() - before));
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        Ok(())
    }

    pub fn character(&self) -> Option<&crt_core::character::CharacterProfile> {
        self.campaign.as_ref()?.character.as_deref()
    }

    pub(crate) fn tumbled(&self) -> &[u64] {
        self.campaign.as_ref().map_or(&[], |c| &c.tumbled)
    }

    pub(crate) fn starting_holsters(&self) -> &[(u64, u64)] {
        self.campaign.as_ref().map_or(&[], |c| &c.starting_holsters)
    }

    pub(crate) fn starting_pouches(&self) -> &[(u64, u64)] {
        self.campaign.as_ref().map_or(&[], |c| &c.starting_pouches)
    }

    pub(crate) fn starting_cells(&self) -> &[(u64, u64)] {
        self.campaign.as_ref().map_or(&[], |c| &c.starting_cells)
    }

    pub(crate) fn packed_start(&self) -> bool {
        self.campaign.as_ref().is_some_and(|c| c.packed_start)
    }

    pub(crate) fn capped_loads(&self) -> &[(u64, u16)] {
        self.campaign.as_ref().map_or(&[], |c| &c.capped_loads)
    }

    pub(crate) fn character_options(&self) -> Option<&crt_core::character::CharacterOptions> {
        self.campaign.as_ref()?.options.as_ref()
    }

    pub(crate) fn survivor_name(&self) -> Option<&str> {
        self.character_options()
            .and_then(|o| o.name.as_deref())
            .or_else(|| {
                self.compatibility
                    .as_deref()
                    .and_then(|c| c.imported.as_ref())
                    .map(|save| save.name())
                    .filter(|name| !name.is_empty())
            })
    }

    pub fn training(&self) -> Option<&crt_core::character::Training> {
        self.world.training()
    }

    pub fn region_coord(&self) -> RegionCoord {
        if self.scenario_world() {
            let [x, y] = self.world.atlas_position();
            return RegionCoord::new(x, y);
        }
        self.world
            .level_coord()
            .map_or(RegionCoord::VALLEY, |c| c.region)
    }

    /// A multi-storey starting building occupies the region east of the
    /// central map. Its name stays with that region when the player leaves.
    pub(crate) fn scenario_region(&self) -> Option<RegionCoord> {
        if let Some([x, y, _]) = self.world.scenario_origin() {
            return Some(RegionCoord::new(x, y));
        }
        let campaign = self.campaign.as_ref()?;
        campaign.options.as_ref().filter(|o| o.map_start)?;
        Some(if campaign.building.is_some() {
            Building::REGION
        } else {
            RegionCoord::VALLEY
        })
    }

    pub(crate) fn bn_world(&self) -> Option<&crt_core::BnSave> {
        self.compatibility
            .as_ref()?
            .imported
            .as_ref()
            .filter(|s| s.has_world())
    }

    pub fn region_kind(&self) -> RegionKind {
        self.kind_of(self.region_coord())
    }

    pub fn region_name(&self) -> &str {
        if self.scenario_world() {
            return self
                .world
                .drawn_terrain(self.world.player())
                .unwrap_or("unknown");
        }
        if SiteStairs::lab_depth(self.world.active_zone()).is_some() {
            return self
                .campaign
                .as_ref()
                .and_then(Campaign::stairs)
                .map_or("valley", |s| s.floor_name(self.world.active_zone()));
        }
        self.world
            .level_coord()
            .and_then(|c| self.floor_name(c))
            .unwrap_or("valley")
    }

    pub fn region_exit(&self, dir: Direction) -> Option<Point> {
        let campaign = self.campaign.as_ref()?;
        if campaign.imported {
            return (campaign.rules >= CampaignRules::NativeTravel)
                .then(|| self.world.native_exit(dir).map(|(p, _)| p))
                .flatten();
        }
        if self.world.elevation() != 0 {
            return self.tunnel_exit(dir);
        }
        let coord = self.region_coord();
        if campaign
            .building_at(coord.neighbor(dir)?)
            .is_some_and(|b| !b.available(&self.world))
        {
            return None;
        }
        campaign.gate(coord, self.world.map(), dir)
    }

    pub fn visited_regions(&self) -> impl Iterator<Item = RegionCoord> + '_ {
        self.campaign.iter().flat_map(|c| c.names.keys().copied())
    }

    pub(crate) fn kind_of(&self, coord: RegionCoord) -> RegionKind {
        if self.scenario_world() {
            let id = self
                .world
                .scenario_terrain([coord.x, coord.y, 0])
                .unwrap_or_default();
            return if id.starts_with("road_") || id.starts_with("bridge_") {
                RegionKind::Road
            } else if id.starts_with("house_") || id.starts_with("s_") {
                RegionKind::City
            } else if id.is_empty()
                || id == "field"
                || ["forest", "lake_", "river_"]
                    .iter()
                    .any(|prefix| id.starts_with(prefix))
            {
                RegionKind::Wilderness
            } else {
                RegionKind::Special
            };
        }
        self.campaign
            .as_ref()
            .map_or(RegionKind::Valley, |c| c.plan.kind(coord))
    }

    pub(crate) fn is_rock_border(&self, coord: RegionCoord) -> bool {
        if self.scenario_world() {
            return self.world.scenario_terrain([coord.x, coord.y, 0]) == Some("rock_border");
        }
        self.campaign
            .as_ref()
            .is_some_and(|c| c.plan.is_rock_border(coord))
    }

    /// Whether a map that was read shows the region at `coord`.
    pub(crate) fn map_shows(&self, coord: RegionCoord) -> bool {
        if self.scenario_world() {
            return self
                .world
                .scenario_terrain([coord.x, coord.y, 0])
                .is_some_and(|id| self.world.chart_shows([coord.x, coord.y, 0], id));
        }
        let campaign = self.campaign.as_ref().filter(|c| !c.imported);
        campaign.is_some_and(|c| {
            let catalog = self.world.map().catalog();
            self.world.charts().any(|chart| {
                chart.covers([coord.x, coord.y])
                    && c.plan.shows(catalog, c.maps, coord, &chart.terrain)
            })
        })
    }

    pub fn neighbor_kind(&self, dir: Direction) -> Option<RegionKind> {
        if self.scenario_world() {
            return Some(self.kind_of(self.region_coord().neighbor(dir)?));
        }
        let plan = self.campaign.as_ref().filter(|c| !c.imported)?.plan;
        Some(plan.kind(plan.neighbor(self.region_coord(), dir)?))
    }

    pub fn road(&self, dir: Direction) -> bool {
        if self.scenario_world() {
            return self.neighbor_kind(dir) == Some(RegionKind::Road);
        }
        self.campaign
            .as_ref()
            .is_some_and(|c| !c.imported && c.plan.road(self.region_coord(), dir))
    }

    pub(crate) fn native_driver(&self) -> bool {
        self.campaign
            .as_ref()
            .is_some_and(|c| c.imported && c.rules >= CampaignRules::NativeTransport)
            && self.world.boarded_vehicle().is_some()
    }

    /// One square of an autodrive run, over a road gate if the goal is in the
    /// next region. A BN map has no road plan.
    pub(crate) fn autodrive_step(
        &mut self,
        id: u32,
    ) -> Result<Option<crt_core::vehicles::AutodriveStop>> {
        let campaign = self.campaign.as_mut().context("not a campaign")?;
        if campaign.imported {
            return self.world.step_autodrive(id);
        }
        let zone = self.world.wheels_zone().to_owned();
        let stop = self
            .world
            .step_autodrive_with_frontier(id, &campaign.plan, campaign.maps)?;
        if self.world.wheels_zone() != zone {
            let coord = RegionCoord::from_zone_id(self.world.wheels_zone())
                .context("missing surface destination")?;
            if !campaign.names.contains_key(&coord) {
                let data = self.world.map().catalog();
                let (_, name) = campaign.generate_for_restore(data, coord)?;
                campaign.names.insert(coord, name);
            }
        }
        Ok(stop)
    }

    /// The next region and a square for it, if `at` is the road exit of
    /// this one.
    pub(crate) fn road_beyond(&self, at: Point) -> Option<(String, Point)> {
        let campaign = self.campaign.as_ref().filter(|c| !c.imported)?;
        let coord = self.region_coord();
        let world = &self.world;
        let map = world.zone_map(world.wheels_zone()).unwrap_or(world.map());
        SIDES.into_iter().find_map(|dir| {
            let next = coord.neighbor(dir)?;
            let gate = campaign.plan.exit(coord, map, dir)?;
            if gate != at || !campaign.plan.road(coord, dir) {
                return None;
            }
            // The run ends on arrival there, so the square stays unused.
            Some((next.zone_id(), at))
        })
    }

    pub(crate) fn drive(
        &mut self,
        action: crt_core::vehicles::VehicleAction,
    ) -> Result<crt_core::vehicles::VehicleReport> {
        let campaign = self.campaign.as_mut().context("not a campaign")?;
        if campaign.imported {
            if campaign.scenario_world {
                return self.world.drive_scenario_vehicle(campaign.maps, action);
            }
            if campaign.rules >= CampaignRules::NativeTransport {
                return self.world.drive_native_vehicle(action);
            }
            let id = self.world.boarded_vehicle().context("no driver")?.id;
            return self.world.vehicle_action(id, action);
        }
        let report =
            campaign
                .plan
                .drive_with_gates(&mut self.world, campaign.maps, action, |at| {
                    campaign.building_at(at).map(|b| SIDES.map(|d| b.gate(d)))
                })?;
        if let Some(name) = &report.new_region {
            let coord = RegionCoord::from_zone_id(self.world.wheels_zone())
                .context("missing surface destination")?;
            campaign.names.insert(coord, name.clone());
        }
        Ok(report)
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
        // Held furniture goes along over the border. A failed push or pull
        // takes its time here, and the survivor stays.
        if self.furniture_meets_border(dir) {
            let drawn = self.with_drawn_way(dir);
            if drawn.world.leads_furniture_out(dir) {
                self.clear_work_reports();
                let before = self.world.elapsed_moves();
                let outcome = drawn.lead_furniture(self, dir);
                self.last = Some((outcome, self.world.elapsed_moves() - before));
                if self.world.hp() == 0 {
                    self.phase = Phase::Dead;
                }
                return Ok(());
            }
        }
        // A map is only a valid destination once every resident is
        // registered. A failed placement must leave the old gate intact.
        let mut next = self.clone();
        if let Some(campaign) = next.campaign.as_ref().filter(|c| c.imported) {
            let before = next.world.elapsed_moves();
            let outcome = if campaign.scenario_world && next.world.struggle_before_crossing(dir) {
                Outcome::Waited
            } else {
                // A failed escape must not generate the neighboring area.
                next.world.draw_native_neighbor(campaign.maps, dir)?;
                let closed =
                    campaign.scenario_world && next.region_exit(dir) != Some(next.world.player());
                if closed || next.world.scenario_melee_target(dir) {
                    // Generation can reveal an occupant, a door or a wall on
                    // the exact landing. A swing and a door are paid steps, and
                    // the survivor stays on this map.
                    let result = next.world.apply(crt_core::Action::Step(dir));
                    if result == Outcome::Blocked {
                        self.last = Some((result, 0));
                        return Ok(());
                    }
                    result
                } else {
                    if campaign.rules >= CampaignRules::NativeTransport && next.world.is_riding() {
                        next.world.ride_native_horizontal(dir)?;
                    } else {
                        next.world.travel_native_horizontal(dir)?;
                    }
                    next.populate_residents()?;
                    Outcome::Moved
                }
            };
            next.clear_work_reports();
            next.last = Some((outcome, next.world.elapsed_moves() - before));
            if next.world.hp() == 0 {
                next.phase = Phase::Dead;
            }
        } else {
            next.change_region(dir)?;
        }
        *self = next;
        Ok(())
    }

    fn change_region(&mut self, dir: Direction) -> Result<()> {
        if self.world.elevation() != 0 {
            return self.change_tunnel(dir);
        }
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
            ensure!(
                self.world.visited_zones().count() < crt_core::WorldSnapshot::MAX_ZONES,
                "visited region limit reached"
            );
            let (world, map_id) = campaign.generate(self.world.map().catalog(), coord, dir)?;
            name = Some(map_id);
            let at = if let Some(building) = campaign.building_at(coord) {
                let index = SIDES
                    .iter()
                    .position(|&d| d == dir)
                    .context("invalid region direction")?;
                building
                    .gate(SIDES[(index + 2) % 4])
                    .context("missing arrival gate")?
            } else {
                world.player()
            };
            (at, Some(world))
        };
        let before = self.world.elapsed_moves();
        let cost = if self.world.is_riding() {
            self.world.ride_across_boundary(&id, fresh, arrival)?
        } else {
            let cost = self.world.elapsed_cost(MOVES_PER_TURN);
            self.world.enter_zone_at(&id, fresh, arrival)?;
            cost
        };
        if let Some(name) = name {
            campaign.names.insert(coord, name);
        }
        self.populate_residents()?;
        self.clear_work_reports();
        self.drain_mapgen_notices();
        self.world.advance_travel(cost)?;
        self.last = Some((Outcome::Moved, self.world.elapsed_moves() - before));
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        Ok(())
    }

    fn drain_mapgen_notices(&mut self) {
        #[cfg(feature = "lua")]
        if let Some(maps) = self.campaign.as_ref().map(|c| c.maps) {
            for line in maps.take_mapgen_notices() {
                self.world.add_lua_notice(line);
            }
        }
    }
}

impl<'a> Mission<'a> {
    /// Whether the stair square `p` on the active floor leads to an accessible
    /// destination floor in at least one of its stair directions.
    pub(crate) fn has_accessible_stair_with_probe(
        &self,
        p: Point,
        probe: &mut Option<World<'a>>,
    ) -> bool {
        let Some(cell) = self.world.map().at(p) else {
            return false;
        };
        [Vertical::Up, Vertical::Down]
            .into_iter()
            .any(|dir| dir.available(cell) && self.stair_leads_to_floor(p, dir, probe))
    }

    fn stair_leads_to_floor(&self, p: Point, dir: Vertical, probe: &mut Option<World<'a>>) -> bool {
        let Some(c) = &self.campaign else {
            return false;
        };
        if c.imported {
            if c.rules < CampaignRules::NativeFloors {
                return false;
            }
            if !self.world.active_explosives().is_empty() {
                return self
                    .world
                    .level_coord()
                    .and_then(|at| at.neighbor(dir))
                    .is_some();
            }
            let usable = |w: &World<'a>| {
                w.can_travel_native(dir)
                    || w.can_draw_native_floor(dir)
                    || w.native_stair_push(dir).is_some()
                    || w.native_one_way_stair(dir).is_some()
            };
            if p == self.world.player()
                && self.world.hp() > 0
                && self.world.boarded_vehicle().is_none()
            {
                return usable(&self.world);
            }
            return self
                .prepare_stair_probe(p, false, probe)
                .is_some_and(usable);
        }
        if !self.levels_enabled() {
            return false;
        }
        let keep_community = self
            .world
            .level_coord()
            .and_then(|at| c.building_at(at.region))
            .is_some_and(|b| b.id == "hub_01");
        let opposite = match dir {
            Vertical::Up => Vertical::Down,
            Vertical::Down => Vertical::Up,
        };
        let could_be_joined = self
            .world
            .level_coord()
            .and_then(|at| at.neighbor(dir))
            .is_some_and(|to| {
                self.world
                    .zone_map(&to.zone_id())
                    .and_then(|m| m.at(p))
                    .is_some_and(|cell| opposite.available(cell))
            });
        if could_be_joined {
            let joined = if p == self.world.player() {
                self.world.joined_stairs(dir).is_some()
            } else {
                self.prepare_stair_probe(p, keep_community, probe)
                    .is_some_and(|w| w.joined_stairs(dir).is_some())
            };
            if joined {
                return true;
            }
        }
        if let Some(s) = c.stairs() {
            let zone = self.world.active_zone();
            let matches_vertical = match (zone, dir) {
                ("valley", Vertical::Down) => !s.ascent_only && p == s.down,
                (SiteStairs::ZONE, Vertical::Up) => p == s.up,
                _ => false,
            };
            let matches_lab = s.is_lab()
                && s.lower == s.surface
                && self.world.layered_floors_enabled()
                && matches!(
                    (SiteStairs::lab_depth(zone), dir),
                    (Some(1), Vertical::Down)
                        | (Some(2), Vertical::Up | Vertical::Down)
                        | (Some(3), Vertical::Up)
                )
                && self
                    .world
                    .map()
                    .lab_landings()
                    .is_some_and(|(up, down)| match dir {
                        Vertical::Up => up == Some(p),
                        Vertical::Down => down == Some(p),
                    });
            if matches_vertical || matches_lab {
                return true;
            }
        }
        let Some(at) = self.world.level_coord() else {
            return false;
        };
        if let Some(building) = c.building_at(at.region) {
            let Some(to) = at.neighbor(dir) else {
                return false;
            };
            if building.sections(to.z).is_none() {
                return false;
            }
            if !self.world.active_explosives().is_empty() {
                return true;
            }
            if p == self.world.player()
                && self.world.hp() > 0
                && self.world.boarded_vehicle().is_none()
            {
                return building.can_travel(&self.world, dir);
            }
            return self
                .prepare_stair_probe(p, keep_community, probe)
                .is_some_and(|w| building.can_travel(w, dir));
        }
        if at == LevelCoord::surface(RegionCoord::VALLEY) {
            return self
                .valley
                .as_ref()
                .and_then(|v| v.region.vertical_access(dir))
                == Some(p);
        }
        at.neighbor(dir)
            .is_some_and(|to| to.z == 0 || self.floor_name(to).is_some())
    }

    fn prepare_stair_probe<'b>(
        &self,
        p: Point,
        keep_community: bool,
        probe: &'b mut Option<World<'a>>,
    ) -> Option<&'b World<'a>> {
        let world = probe.get_or_insert_with(|| {
            let mut copy = if keep_community {
                self.world.clone()
            } else {
                self.world.navigation_copy()
            };
            copy.unlock_debug_menu();
            if copy.hp() == 0 {
                let _ = copy.debug_full_heal();
            }
            if keep_community {
                let _ = copy.debug_clear_area_monsters();
            }
            copy
        });
        if world.boarded_vehicle().is_some() && world.player() == p {
            let (width, height) = (world.map().width(), world.map().height());
            'detach: for y in 0..height {
                for x in 0..width {
                    let q = Point { x, y };
                    if q != p && world.debug_teleport_local(q).is_ok() {
                        break 'detach;
                    }
                }
            }
        }
        world.debug_teleport_local(p).ok()?;
        Some(world)
    }
}
