//! Relay missions have a time budget. Mapgen encounters allow free exploration.

mod campaign;
mod clock;
mod community;
mod crafting;
mod debug_overmap;
pub use clock::ClockStart;
mod diary;
#[cfg(test)]
pub(crate) use diary::DiaryChange;
pub(crate) use diary::{format_change, format_date, format_time, Diary};
mod memorial;
mod powers;
pub(crate) use powers::PowerOptions;
mod ranged;
mod refuge;
mod sector;
pub(crate) mod tutorial;
mod unfinished;

use campaign::Campaign;
pub(crate) use campaign::{CampaignRules, SIDES};

use anyhow::{ensure, Context, Result};
use crt_core::overmap::{Landscape, Overmap, Site, REGION_SIZE, SECTOR_SIZE};
use crt_core::{
    Action, BodyPart, Catalog, Cell, Direction, InjuryKind, Item, ItemSource, MapLibrary, MapSpec,
    Outcome, Point, Survivor, WeaponWear, World, ZombieKind, MOVES_PER_TURN,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scenario {
    map: MapSpec,
    start: Point,
    battery: Point,
    relay: Point,
    turn_limit: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Exploring,
    FindBattery,
    ReachRelay,
    Transmitted,
    TimedOut,
    Dead,
}

impl Phase {
    pub fn finished(self) -> bool {
        matches!(self, Self::Transmitted | Self::TimedOut | Self::Dead)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PickupMode {
    #[default]
    Automatic,
    Manual,
    Dangerous,
}

impl PickupMode {
    pub fn configure(self, world: &mut World) {
        world.set_manual_pickup(self != Self::Automatic);
        world.set_dangerous_pickups(self == Self::Dangerous);
    }

    pub fn of(world: &World) -> Self {
        if world.dangerous_pickups() {
            Self::Dangerous
        } else if world.manual_pickup() {
            Self::Manual
        } else {
            Self::Automatic
        }
    }
}

/// Optional supplies on the square north of the starting position.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ShelterKit {
    #[default]
    Standard,
    Water,
    Armor,
}

#[derive(Clone)]
pub struct Valley {
    pub region: Overmap,
    pub solution: Vec<Action>,
    /// A pile that made the automatic walking route lethal through overburden.
    pub avoid_pickup: Option<Point>,
    /// Location of the survival cabin's extra equipment, even after it has been collected.
    pub cache: Option<Point>,
    /// Two copies from the BN catalog on the floor north of the starting square.
    pub shelter_item: Option<Item>,
    pub kit: ShelterKit,
}

/// Optional starting injury, applied once before any movement or combat.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wound {
    pub part: BodyPart,
    pub kind: InjuryKind,
    pub damage: u16,
}

impl std::str::FromStr for Wound {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let mut fields = text.split(':');
        let part = fields
            .next()
            .and_then(BodyPart::from_id)
            .context("expected torso, head, eyes, arm_l, arm_r, leg_l or leg_r")?;
        let kind = match fields.next() {
            Some("bash") => InjuryKind::Bash,
            Some("cut") => InjuryKind::Cut,
            Some("stab") => InjuryKind::Stab,
            Some("bullet") => InjuryKind::Bullet,
            Some("bite") => InjuryKind::Bite,
            _ => anyhow::bail!("expected bash, cut, stab, bullet or bite"),
        };
        let damage = fields
            .next()
            .and_then(|s| s.parse().ok())
            .filter(|&n| n > 0)
            .context("expected positive wound damage")?;
        ensure!(fields.next().is_none(), "expected PART:TYPE:DAMAGE");
        Ok(Self { part, kind, damage })
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InjuryStart {
    pub wound: Option<Wound>,
}

/// Changes to web starts within the same campaign wave. A restored game
/// must issue its original item ids before the first resident is registered.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartVersion {
    Current,
    LegacyValley,
    LooseNpcOutfits,
}

/// A saved run and a new run must initialize and price the same world.
/// Resolve the catalog-dependent fields before entering this shared path.
#[derive(Clone, Copy, Default)]
pub struct Start<'s> {
    pub campaign: bool,
    /// The character's starting terrain belongs to a generated BN overmap.
    pub scenario_world: bool,
    /// Restore a scenario whose profession issued guns outside their holsters.
    pub(crate) loose_guns: bool,
    /// Restore a scenario whose profession issued the spare magazines loose.
    pub(crate) loose_magazines: bool,
    /// Restore a scenario whose profession issued the device batteries loose.
    pub(crate) loose_cells: bool,
    /// Restore a scenario that laid the contents of the profession's items
    /// beside them and gave a drink the default charges of its type.
    pub(crate) unpacked: bool,
    /// Reproduce starts that refused a load larger than the integral magazine.
    pub(crate) reject_overfilled_guns: bool,
    pub campaign_rules: CampaignRules,
    pub wandering_hordes: bool,
    /// BN's `RANDOM_NPC`, off unless chosen.
    pub random_npcs: bool,
    /// Opt-in outer frontier wildlife/city spawns and safe road-connected
    /// vehicle preservation. `None` enables on new `Wave::CURRENT` campaigns
    /// while restored saves pass their persisted `Some(bool)`.
    pub frontier_spawns: Option<bool>,
    pub powers: PowerOptions,
    pub site: Option<&'s str>,
    pub quest_giver: Option<&'s str>,
    pub quest_id: Option<&'s str>,
    pub hazard: Option<(crt_core::FieldKind, u8)>,
    pub bn_import: Option<&'s crt_core::BnSave>,
    pub character: Option<&'s crt_core::character::CharacterOptions>,
    pub clock: ClockStart,
    /// A chapter of the tutorial, a scenario world of its own.
    pub(crate) tutorial: Option<&'static tutorial::Chapter>,
    pub seed: Option<u64>,
    pub encounter: Option<&'s str>,
    pub sector: Option<&'s str>,
    pub survivor: Option<Survivor>,
    pub shelter_item: Option<&'s str>,
    pub pickup: PickupMode,
    pub kit: ShelterKit,
    pub weapon_wear: WeaponWear,
    pub injury_start: Option<InjuryStart>,
    pub combat: bool,
    pub ranged: bool,
    pub ranged_kit: Option<&'s str>,
    /// Only for a save from before garments could share a layer: dress the
    /// start by the older rule.
    pub single_layers: bool,
}

impl Start<'_> {
    /// A new scenario start packs the profession's items as BN does.
    fn packs_outfit(&self, version: StartVersion) -> bool {
        self.scenario_world
            && version == StartVersion::Current
            && !self.unpacked
            && self.character.is_some_and(|options| options.map_start)
    }

    // Respirators need the weather rules during starting equipment selection.
    // Older imports must keep their original outfit and item placement.
    fn imports_respirators(self) -> bool {
        self.campaign
            && self.bn_import.is_some()
            && self.campaign_rules >= CampaignRules::FungalInfection
    }

    fn resolved_frontier_spawns(self) -> bool {
        self.frontier_spawns.unwrap_or_else(|| {
            self.campaign
                && !self.scenario_world
                && crt_core::overmap::Frontier::supports_frontier_spawns(self.campaign_rules.wave())
        })
    }

    pub fn build<'a>(self, data: &'a Catalog, maps: Option<&'a MapLibrary>) -> Result<Mission<'a>> {
        let mut mission = self.prepare(data, maps)?;
        mission.activate_start()?;
        Ok(mission)
    }

    /// Keep the surface pristine for direct snapshot restoration. A restart
    /// uses the fully activated mission, including its initial lower floor.
    pub(crate) fn prepare<'a>(
        self,
        data: &'a Catalog,
        maps: Option<&'a MapLibrary>,
    ) -> Result<Mission<'a>> {
        self.prepare_scenario(data, maps, StartVersion::Current)
    }

    /// Old checkpoints must regenerate the original valley even if their
    /// scenario has since gained a connected building.
    pub(crate) fn prepare_scenario<'a>(
        mut self,
        data: &'a Catalog,
        maps: Option<&'a MapLibrary>,
        version: StartVersion,
    ) -> Result<Mission<'a>> {
        let legacy_start = version == StartVersion::LegacyValley;
        ensure!(
            !self.scenario_world
                || self.campaign
                    && self.character.is_some_and(|o| o.map_start)
                    && crt_core::overmap::Frontier::supports_frontier_spawns(
                        self.campaign_rules.wave()
                    )
                    && !legacy_start
                    && self.bn_import.is_none()
                    && self.site.is_none()
                    && self.quest_giver.is_none()
                    && !self.wandering_hordes
                    && !self.random_npcs
                    && !self.resolved_frontier_spawns()
                    && self.shelter_item.is_none()
                    && self.kit == ShelterKit::Standard,
            "invalid scenario world settings"
        );
        ensure!(
            data.world_setup().is_default()
                || self.campaign && self.tutorial.is_none() && self.bn_import.is_none(),
            "world options need a new campaign"
        );
        ensure!(
            self.frontier_spawns != Some(true)
                || (self.campaign
                    && crt_core::overmap::Frontier::supports_frontier_spawns(
                        self.campaign_rules.wave(),
                    )),
            "frontier spawns require current wave campaign rules"
        );
        ensure!(
            !self.wandering_hordes
                || self.campaign
                    && self.campaign_rules >= CampaignRules::Hordes
                    && !self.bn_import.is_some_and(|s| s.has_world()),
            "wandering hordes require a new frontier campaign"
        );
        ensure!(
            !self.random_npcs
                || self.campaign
                    && self.campaign_rules >= CampaignRules::Community
                    && !self.bn_import.is_some_and(|s| s.has_world()),
            "random survivors require a new campaign"
        );
        ensure!(
            self.character.is_none()
                || self.campaign && self.campaign_rules >= CampaignRules::Character,
            "a character needs a new campaign"
        );
        ensure!(
            self.hazard.is_none()
                || self.campaign
                    && self.campaign_rules >= CampaignRules::Environment
                    && (self.campaign_rules >= CampaignRules::FungalInfection
                        || !matches!(self.hazard, Some((crt_core::FieldKind::FungicidalGas, _)))),
            "hazards require a new campaign"
        );
        ensure!(
            self.quest_giver.is_none() && self.quest_id.is_none()
                || self.campaign && self.campaign_rules >= CampaignRules::Missions,
            "quest giver requires a campaign with extended missions"
        );
        ensure!(
            self.quest_id.is_none() || self.campaign_rules >= CampaignRules::Objectives,
            "field assignments require a new campaign"
        );
        ensure!(
            self.site.is_none() || self.campaign && self.campaign_rules >= CampaignRules::Levels,
            "a building site needs a new campaign"
        );
        ensure!(
            !self.powers.implants
                || self.campaign_rules >= CampaignRules::Implants
                    && (self.powers.surgery_kit
                        || self.bn_import.is_some()
                        || self.character.is_some_and(|o| o.map_start))
                    && data.implant_rules(),
            "advanced implants require a new surgical campaign or import"
        );
        ensure!(
            !self.powers.smart_purifier || self.campaign_rules >= CampaignRules::Purification,
            "smart purification requires a new campaign"
        );
        ensure!(
            self.powers.active_mutations.is_empty()
                || self.campaign_rules >= CampaignRules::ActiveMutations,
            "active mutation starters require a new campaign"
        );
        ensure!(
            !self.powers.mutation_kit || self.campaign_rules >= CampaignRules::Mutagenics,
            "mutation supplies require a new campaign"
        );
        ensure!(
            self.powers.is_empty() || self.campaign && self.campaign_rules >= CampaignRules::Powers,
            "augmentation and magic options require a new campaign"
        );
        let nearby = self.bn_import.filter(|s| s.has_world());
        if let Some(save) = self.bn_import {
            save.validate()?;
            ensure!(
                save.wave() == self.campaign_rules.wave(),
                "BN import and campaign rules come from different waves"
            );
            ensure!(
                nearby.is_none()
                    || (self.campaign_rules >= CampaignRules::Neighborhood
                        && save.spell_study().map_or(true, |study| {
                            self.campaign_rules
                                >= if study.practice.is_some() {
                                    CampaignRules::NativeSpellPractice
                                } else {
                                    CampaignRules::NativeSpellStudy
                                }
                        })
                        && (save.native_lesson().is_none()
                            || self.campaign_rules >= CampaignRules::NativeTraining)
                        && save.includes_death_blasts()
                            == (self.campaign_rules >= CampaignRules::DeathBlasts)
                        && save.includes_death_effects()
                            == (self.campaign_rules >= CampaignRules::DeathEffects)
                        && save.includes_robot_pulses()
                            == (self.campaign_rules >= CampaignRules::RobotPulses)
                        && save.includes_monster_guns()
                            == (self.campaign_rules >= CampaignRules::MonsterGuns)
                        && save.includes_native_robot_items()
                            == (self.campaign_rules >= CampaignRules::NativeRobotItems)
                        && save.includes_native_robot_controls()
                            == (self.campaign_rules >= CampaignRules::NativeRobotControls)
                        && save.includes_native_companion_actions()
                            == (self.campaign_rules >= CampaignRules::NativeCompanionActions)
                        && save.includes_native_companions()
                            == (self.campaign_rules >= CampaignRules::NativeCompanions)
                        && save.includes_native_pet_push()
                            == (self.campaign_rules >= CampaignRules::NativePetPush)
                        && save.includes_native_mounted_combat()
                            == (self.campaign_rules >= CampaignRules::NativeMountedCombat)
                        && save.includes_native_pet_stash_activity()
                            == (self.campaign_rules >= CampaignRules::NativePetStashActivity)
                        && save.includes_native_mount_stairs()
                            == (self.campaign_rules >= CampaignRules::NativeMountStairs)
                        && save.includes_native_mount_fear()
                            == (self.campaign_rules >= CampaignRules::NativeMountFear)
                        && save.includes_native_pet_training()
                            == (self.campaign_rules >= CampaignRules::NativePetTraining)
                        && save.includes_native_pet_play()
                            == (self.campaign_rules >= CampaignRules::NativePetPlay)
                        && save.includes_native_pet_feeding()
                            == (self.campaign_rules >= CampaignRules::NativePetFeeding)
                        && save.includes_native_pet_armor()
                            == (self.campaign_rules >= CampaignRules::NativePetArmor)
                        && save.includes_native_pet_bags()
                            == (self.campaign_rules >= CampaignRules::NativePetBags)
                        && save.includes_native_pet_leashes()
                            == (self.campaign_rules >= CampaignRules::NativePetLeashes)
                        && save.includes_native_cages()
                            == (self.campaign_rules >= CampaignRules::NativeCages)
                        && save.includes_native_evolution()
                            == (self.campaign_rules >= CampaignRules::NativeEvolution)
                        && save.includes_native_carriers()
                            == (self.campaign_rules >= CampaignRules::NativeCarriers)
                        && save.includes_native_dogs()
                            == (self.campaign_rules >= CampaignRules::NativeDogs)
                        && save.includes_native_city()
                            == (self.campaign_rules >= CampaignRules::NativeCity)
                        && save.includes_native_packs()
                            == (self.campaign_rules >= CampaignRules::NativePacks)
                        && save.includes_native_animals()
                            == (self.campaign_rules >= CampaignRules::NativeAnimals)
                        && save.includes_native_horde()
                            == (self.campaign_rules >= CampaignRules::NativeHorde)
                        && save.includes_native_tracker()
                            == (self.campaign_rules >= CampaignRules::NativeTracker)
                        && save.includes_native_mission_world()
                            == (self.campaign_rules >= CampaignRules::NativeMissionWorld)
                        && save.includes_native_provision()
                            == (self.campaign_rules >= CampaignRules::NativeProvision)
                        && save.includes_native_records()
                            == (self.campaign_rules >= CampaignRules::NativeRecords)
                        && (!save.includes_native_boarding()
                            || self.campaign_rules >= CampaignRules::NativeBoarding)
                        && save.includes_native_followups()
                            == (self.campaign_rules >= CampaignRules::NativeFollowups)
                        && save.includes_native_targets()
                            == (self.campaign_rules >= CampaignRules::NativeTargets)
                        && save.includes_native_progress()
                            == (self.campaign_rules >= CampaignRules::NativeProgress)
                        && save.includes_conditions()
                            == (self.campaign_rules >= CampaignRules::NativeConditions)
                        && save.includes_floors()
                            == (self.campaign_rules >= CampaignRules::NativeFloors)
                        && (!save.includes_regions()
                            || self.campaign_rules >= CampaignRules::NativeTravel)
                        && (!save.includes_traps() || self.campaign_rules >= CampaignRules::Traps)
                        && save.includes_power_networks()
                            == (self.campaign_rules >= CampaignRules::PowerNetworks)
                        && self.quest_giver.is_none()
                        && self.quest_id.is_none()
                        && self.site.is_none()
                        && self.hazard.is_none()
                        && !self.powers.augmentation_kit
                        && !self.powers.surgery_kit
                        && !self.powers.mutation_kit
                        && !self.powers.smart_purifier
                        && self.powers.active_mutations.is_empty()
                        && (self.powers.is_empty() || save.includes_progress())
                        && self.shelter_item.is_none()
                        && self.kit == ShelterKit::Standard),
                "invalid BN world start"
            );
            ensure!(
                self.campaign
                    && self.campaign_rules >= CampaignRules::Compatibility
                    && save.includes_progress() == (self.campaign_rules >= CampaignRules::Heritage)
                    && save.radiation().is_some()
                        == (self.campaign_rules >= CampaignRules::Radiation)
                    && (self.campaign_rules >= CampaignRules::VehicleCables
                        || !save.has_vehicle_cables())
                    && (self.campaign_rules >= CampaignRules::TankLiquids
                        || !save.has_tank_liquids() && !save.has_bottled_poison())
                    && (save.base_speed().is_none()
                        || self.campaign_rules >= CampaignRules::NativeSpeed)
                    && (self.campaign_rules >= CampaignRules::FungalInfection
                        || !save.has_fungal_duration()
                            && !save.has_fungicidal_gas()
                            && !save.has_bad_poison()
                            && !save.has_fungicide_morale()
                            && !save.has_gas_mask_state())
                    && (!save.has_disabled_training()
                        || self.campaign_rules >= CampaignRules::NativeSpellPractice)
                    && (!save.has_skill_recovery()
                        || self.campaign_rules >= CampaignRules::SkillRecovery)
                    && save.includes_actors()
                        == (self.campaign_rules >= CampaignRules::NativeActors)
                    && save.base_height().is_some()
                        == (self.campaign_rules >= CampaignRules::AnimalMounts)
                    && save.includes_imported_effects()
                        == (self.campaign_rules >= CampaignRules::ImportedEffects)
                    && save.includes_disease_progression()
                        == (self.campaign_rules >= CampaignRules::DiseaseProgression)
                    && save.includes_native_modifiers()
                        == (self.campaign_rules >= CampaignRules::NativeModifiers)
                    && save.includes_effect_symptoms()
                        == (self.campaign_rules >= CampaignRules::EffectSymptoms)
                    && save.includes_parasites()
                        == (self.campaign_rules >= CampaignRules::Parasites)
                    && save.includes_missions()
                        == (self.campaign_rules >= CampaignRules::NativeMissions)
                    && save.includes_native_inventory()
                        == (self.campaign_rules >= CampaignRules::NativeInventory)
                    && self.character.is_none()
                    && self.ranged_kit.is_none()
                    && self.injury_start.and_then(|start| start.wound).is_none(),
                "invalid campaign for BN import"
            );
            self.survivor = Some(save.profile().survivor(data));
            self.clock.day = Some(save.profile().start_day);
            self.clock.hour = Some(save.calendar().at(0).hour);
        }
        if self.campaign {
            ensure!(
                self.sector.is_none() && self.encounter.is_none() && self.survivor.is_some(),
                "invalid campaign settings"
            );
            let seed = self.seed.context("missing campaign seed")?;
            let mut start_maps = Vec::new();
            let mut location = None;
            let mut implants = Vec::new();
            let mut starting_styles = Vec::new();
            // The start by the options of the world, for a scenario that may
            // name a season.
            let begin = |clock: ClockStart, scenario_day| {
                data.beginning(crt_core::setup::Asked {
                    day: clock.day,
                    hour: clock.hour,
                    season_days: clock.season_days,
                    scenario_day,
                    seed,
                    wave: self.campaign_rules.wave(),
                })
            };
            let mut beginning = begin(self.clock, None)?;
            let mut origin = None;
            let mut boarded = false;
            let profile = if let Some(save) = self.bn_import {
                Some(save.profile().clone())
            } else if let Some(options) = self.character {
                let mut characters = data.character_catalog()?;
                let preview = if self.packs_outfit(version) {
                    characters.preview(data, options, seed)?
                } else {
                    characters.preview_unpacked(data, options, seed)?
                };
                preview.check_budget(options.freeform)?;
                let profile = preview.profile;
                starting_styles.extend(preview.styles.into_values());
                if options.map_start {
                    implants = preview.implants;
                } else if self.campaign_rules >= CampaignRules::Powers {
                    implants.extend(
                        characters.professions[&profile.profession]
                            .bionics
                            .iter()
                            .filter(|id| {
                                if id.as_str() == "bio_geiger"
                                    && self.campaign_rules < CampaignRules::Radiation
                                {
                                    return false;
                                }
                                data.bionic(id).is_some_and(|b| {
                                    if self.campaign_rules >= CampaignRules::DialogueModifiers
                                        && b.passive_dialogue()
                                    {
                                        true
                                    } else if self.powers.surgery_kit {
                                        data.bionic_support(b, self.campaign_rules.wave())
                                            || self.campaign_rules >= CampaignRules::FungalInfection
                                                && b.taste_blocker()
                                    } else {
                                        b.supported()
                                    }
                                })
                            })
                            .cloned(),
                    );
                    if self.powers.surgery_kit {
                        let ids: Vec<_> = implants.iter().map(String::as_str).collect();
                        let wave = self.campaign_rules.wave();
                        implants = data
                            .with_included(&ids, wave)
                            .into_iter()
                            .map(str::to_owned)
                            .collect();
                    }
                }
                let library = maps.context("missing campaign maps")?;
                if self.scenario_world {
                    location = Some(
                        characters
                            .start_location(&profile.location)
                            .with_context(|| {
                                format!("missing starting location {}", profile.location)
                            })?
                            .clone(),
                    );
                } else if self.campaign_rules >= CampaignRules::Levels {
                    start_maps = characters.projected_start_maps(&profile.location, data, library);
                } else {
                    start_maps = characters.start_maps(&profile.location, data, library);
                }
                let player = self
                    .survivor
                    .as_mut()
                    .context("missing campaign survivor")?;
                *player = Survivor {
                    stamina: player.stamina,
                    ..profile.survivor(data)
                };
                beginning = begin(self.clock, Some(profile.start_day))?;
                self.clock.day = Some(beginning.day);
                if options.map_start {
                    boarded = characters.boarded_start(&profile.location);
                    origin = Some((
                        characters
                            .scenarios
                            .remove(&profile.scenario)
                            .context("missing scenario")?,
                        characters
                            .professions
                            .remove(&profile.profession)
                            .context("missing profession")?,
                    ));
                }
                Some(profile)
            } else if self.campaign_rules >= CampaignRules::Character {
                Some(crt_core::character::CharacterProfile::valley(
                    self.survivor.context("missing campaign survivor")?,
                    beginning.day,
                ))
            } else {
                None
            };
            let bordered = origin
                .as_ref()
                .is_some_and(|(scene, _)| scene.flags.contains("BORDERED"));
            let setup = Start {
                ranged: true,
                ranged_kit: None,
                ..self
            };
            let (mut game, generated) = if let Some(location) = location {
                let scene = &origin.as_ref().context("missing scenario")?.0;
                let maps = maps.context("missing scenario maps")?;
                let survivor = self.survivor.context("missing survivor")?;
                let wave = self.campaign_rules.wave();
                let wave = wave.context("missing scenario rules")?;
                let (mut world, site) = match self.tutorial {
                    Some(chapter) => {
                        let ground = chapter.ground()?;
                        World::new_practice(data, maps, ground, (seed, survivor, wave))?
                    }
                    None => World::new_scenario_with_outfits(
                        data,
                        maps,
                        crt_core::overmap::ScenarioStart {
                            seed,
                            location: &location,
                            bordered,
                            map_extra: scene.map_extra.as_deref(),
                            survivor,
                            wave,
                        },
                        version != StartVersion::LooseNpcOutfits,
                        self.single_layers,
                    )?,
                };
                world.set_weapon_wear(self.weapon_wear);
                self.pickup.configure(&mut world);
                let game = Mission {
                    injury_start: None,
                    compatibility: None,
                    campaign: None,
                    sector: None,
                    sector_battery: None,
                    battery: world.player(),
                    relay: world.player(),
                    limit: u64::MAX,
                    encounter: None,
                    valley: None,
                    survival: true,
                    phase: Phase::Exploring,
                    last: None,
                    diary: Diary::default(),
                    world,
                }
                .with_rules(setup)?;
                (
                    game,
                    Some(crt_core::overmap::SiteStart {
                        site,
                        stairs: None,
                        building: None,
                    }),
                )
            } else {
                (Mission::prepare_valley(data, seed, setup)?, None)
            };
            let alternate = profile.as_ref().filter(|p| {
                self.character
                    .is_some_and(|o| o.map_start || p.location != "sloc_shelter")
            });
            let shaft = !self.scenario_world
                && self.campaign_rules >= CampaignRules::Levels
                && alternate.is_some_and(|p| p.location == "water_tower");
            ensure!(
                !shaft || self.site.is_none(),
                "choose either the shaft or a building entrance"
            );
            let start_site = if generated.is_some() {
                generated
            } else if let Some(profile) = alternate.filter(|_| !shaft) {
                // Legacy campaigns keep their supply cache at the homestead.
                if origin.is_none() {
                    campaign::stock_provisions(&mut game.world)?;
                }
                let region = &game.valley.as_ref().context("no valley")?.region;
                let library = maps.context("missing campaign maps")?;
                Some(if self.campaign_rules >= CampaignRules::Levels {
                    let sites = data.site_catalog()?;
                    if let Some(extra) = origin
                        .as_ref()
                        .and_then(|(scene, _)| scene.map_extra.as_deref())
                    {
                        sites.prepare_scenario(
                            &mut game.world,
                            region,
                            library,
                            &profile.location,
                            &start_maps,
                            extra,
                        )?
                    } else {
                        let prepare = if legacy_start || game.world.wave().is_none() {
                            crt_core::overmap::SiteCatalog::prepare_legacy_expedition
                        } else {
                            crt_core::overmap::SiteCatalog::prepare_expedition
                        };
                        prepare(
                            &sites,
                            &mut game.world,
                            region,
                            library,
                            &profile.location,
                            &start_maps,
                        )?
                    }
                } else {
                    crt_core::overmap::SiteStart {
                        site: game.world.start_in_valley(
                            region,
                            library,
                            &profile.location,
                            &start_maps,
                        )?,
                        stairs: None,
                        building: None,
                    }
                })
            } else {
                None
            };
            if !self.scenario_world
                && origin.is_some()
                && start_site
                    .as_ref()
                    .is_some_and(|s| !s.site.fallback && s.stairs.is_none() && s.building.is_none())
            {
                game.world.prepare_start_house(boarded, seed);
            }
            let plan = crt_core::overmap::Frontier::new(seed)
                .with_frontier_spawns(self.resolved_frontier_spawns())
                .with_bordered(bordered);
            game.campaign = Some(Campaign::new(
                plan,
                maps.context("missing campaign maps")?,
                game.world.map(),
                (self.clock, beginning.calendar),
                self.campaign_rules,
                // Absolute maps cross their actual edges. Only the older
                // region generator needs a gate pointing to each road.
                nearby.is_some() || self.scenario_world,
            )?);
            let campaign = game.campaign.as_mut().expect("new campaign");
            campaign.scenario_world = self.scenario_world;
            campaign.single_layers = self.single_layers;
            campaign.building = start_site
                .as_ref()
                .and_then(|start| start.building.as_ref())
                .map(|start| start.building.clone());
            campaign.start_site = start_site;
            campaign.tutorial = self.tutorial;
            if let Some(id) = self.site.or(shaft.then_some("water_tower")) {
                ensure!(
                    campaign.start_site.is_none(),
                    "choose either a scenario location or a building entrance"
                );
                let sites = data.site_catalog()?;
                let building = crt_core::overmap::Building::new(
                    &sites,
                    data,
                    maps.context("missing maps")?,
                    id,
                    seed,
                )?;
                if shaft {
                    if origin.is_none() {
                        campaign::stock_provisions(&mut game.world)?;
                    }
                    campaign.start_site = Some(crt_core::overmap::SiteStart {
                        site: crt_core::StartSite {
                            map: "water_tower_-1zl".into(),
                            position: building.shaft_entry()?,
                            fallback: false,
                        },
                        stairs: None,
                        building: None,
                    });
                }
                campaign.building = Some(std::sync::Arc::new(building));
            }
            if let Some(save) = self.bn_import {
                campaign.calendar = save.calendar();
            }
            campaign.protect_start = origin
                .as_ref()
                .is_some_and(|(scene, _)| !scene.surrounded(data));
            if campaign.protect_start && !campaign.starts_away() {
                game.world.clear_starting_monsters(game.world.player())?;
            }
            // Equipment selection needs the new weapon rules even when
            // a profession wields a tool before the first turn.
            if self.campaign_rules >= CampaignRules::Tactics {
                game.world.enable_monster_tactics()?;
                if self.campaign_rules >= CampaignRules::AdvancedTactics {
                    game.world.enable_advanced_tactics()?;
                }
                if self.campaign_rules >= CampaignRules::CombatEffects {
                    game.world.enable_combat_effects()?;
                }
                if self.campaign_rules >= CampaignRules::WeaponAttacks {
                    game.world.enable_weapon_attacks()?;
                }
            }
            if self.campaign_rules >= CampaignRules::Thermoregulation {
                if !self.imports_respirators() {
                    game.world.enable_environment(campaign.calendar, seed)?;
                }
                game.world.enable_thermoregulation()?;
            }
            // Head and ear equipment must use the same layers when dressing
            // the new survivor and when a saved outfit is reconstructed.
            if origin.is_some() && self.campaign_rules >= CampaignRules::Senses {
                game.world.enable_senses(campaign.calendar)?;
            }
            if let Some(profile) = profile {
                if origin.is_some() {
                    let legacy = !self.scenario_world || version != StartVersion::Current;
                    let outfit = crt_core::character::ScenarioOutfit {
                        loose_guns: legacy || self.loose_guns,
                        loose_magazines: legacy || self.loose_magazines,
                        loose_cells: legacy || self.loose_cells,
                        packed: self.packs_outfit(version),
                        reject_overfilled_guns: legacy || self.reject_overfilled_guns,
                        transfer_overflow: campaign.starts_away(),
                    };
                    let issued = game.world.equip_scenario_outfit(&profile, outfit)?;
                    campaign.starting_holsters = issued.holstered;
                    campaign.starting_pouches = issued.pouched;
                    campaign.starting_cells = issued.device_cells;
                    campaign.packed_start = outfit.packed;
                    campaign.capped_loads = issued.capped_loads;
                    if outfit.packed {
                        campaign.tumbled.clone_from(&issued.ground);
                    }
                    if outfit.transfer_overflow {
                        campaign.starting_gear = issued.ground;
                    }
                } else if self.character.is_some() {
                    let issued = if self.reject_overfilled_guns {
                        game.world.equip_saved_profile(&profile)?
                    } else {
                        game.world.equip_profile(&profile)?
                    };
                    campaign.capped_loads = issued.capped_loads;
                    // The stairs that lead away must stay clear. Loading
                    // builds the start again, so older games keep theirs.
                    let clears = game.world.in_wave(crt_core::gates::W_CLEAR_STAIRS);
                    if clears && campaign.stairs().is_some() {
                        game.world.hold_starting_gear(&issued.ground)?;
                        campaign.starting_gear = issued.ground;
                    }
                }
                if !self
                    .bn_import
                    .is_some_and(crt_core::BnSave::includes_actors)
                {
                    game.world.enable_training(&profile)?;
                    if game.world.in_wave(crt_core::gates::STAT_GROWTH_FROM_MOD)
                        && data.options().bool("STATS_THROUGH_KILLS") == Some(true)
                    {
                        game.world.enable_stat_growth(None)?;
                    }
                }
                campaign.character = Some(profile.into());
                campaign.options = self.character.cloned();
            }
            if let Some(id) = self.ranged_kit {
                ranged::equip_kit(&mut game.world, data, id)?;
                campaign.ranged_kit = Some(id.to_owned());
            }
            if self.campaign_rules >= CampaignRules::Provisions {
                if self.bn_import.is_none() {
                    game.world.enable_needs()?;
                    if self.campaign_rules >= CampaignRules::DiseaseProgression {
                        game.world.enable_disease_progression()?;
                    }
                    if self.campaign_rules >= CampaignRules::Parasites {
                        game.world.enable_parasites()?;
                    }
                }
                if nearby.is_none() && campaign.start_site.is_none() {
                    campaign::stock_provisions(&mut game.world)?;
                }
            }
            if self.campaign_rules >= CampaignRules::Crafting {
                campaign.recipes = Some(data.recipe_catalog()?.of_wave(game.world.wave()));
                if self.campaign_rules < CampaignRules::GarmentSizing {
                    if self.campaign_rules >= CampaignRules::RepairOutcomes {
                        game.world.enable_repair_outcomes(seed)?;
                    }
                    if self.campaign_rules >= CampaignRules::TailoringAdjustments {
                        game.world.enable_tailoring_adjustments()?;
                    }
                }
                if self.campaign_rules >= CampaignRules::IngredientAge {
                    game.world.enable_ingredient_age()?;
                }
                if let Some(save) = self.bn_import {
                    campaign
                        .learned
                        .extend(save.learned_recipes().map(str::to_owned));
                }
                if origin.is_none() && nearby.is_none() {
                    let home = game
                        .valley
                        .as_ref()
                        .context("no valley")?
                        .region
                        .landmark(Site::Shelter)
                        .context("no shelter")?;
                    crafting::stock_workshop(&mut game.world, home)?;
                    if self.campaign_rules >= CampaignRules::Settlement {
                        let north = home.neighbor(Direction::North).context("no seed shelf")?;
                        for id in ["seed_carrot", "seed_zucchini", "seed_corn"] {
                            game.world.place_single_by_id(north, id)?;
                        }
                        game.world.place_item_by_id(north, "pemmican", 6)?;
                        if self.campaign_rules >= CampaignRules::Environment {
                            for id in ["matches", "mask_gas"] {
                                game.world.place_single_by_id(north, id)?;
                            }
                        }
                    }
                }
                if self.campaign_rules >= CampaignRules::Settlement {
                    game.world.enable_settlement(campaign.calendar)?;
                }
            }
            if self.campaign_rules >= CampaignRules::Environment {
                if self.campaign_rules < CampaignRules::Thermoregulation {
                    game.world.enable_environment(campaign.calendar, seed)?;
                }
                if self.campaign_rules >= CampaignRules::Radiation {
                    let dose = self
                        .bn_import
                        .and_then(crt_core::BnSave::radiation)
                        .unwrap_or_default();
                    game.world.enable_radiation(dose)?;
                }
                if self.campaign_rules >= CampaignRules::HazardFields {
                    game.world.enable_hazard_fields_with_water(
                        self.campaign_rules >= CampaignRules::TrapEffects,
                    )?;
                }
                if self.campaign_rules >= CampaignRules::FoodTemperature {
                    game.world.enable_food_temperature()?;
                }
                if self.campaign_rules >= CampaignRules::WaterSources {
                    game.world.enable_water_sources(seed)?;
                }
                campaign.hazard = self.hazard;
            }
            if self.campaign_rules >= CampaignRules::Mobility {
                game.world.enable_mobility(game.world.skill("swimming"))?;
            }
            if self.campaign_rules >= CampaignRules::Tactics {
                game.world.enable_lifecycle(seed)?;
                if self.campaign_rules >= CampaignRules::DeathEffects {
                    game.world.enable_death_effects()?;
                }
                if self.campaign_rules >= CampaignRules::DeathSpawns {
                    game.world.enable_death_spawns()?;
                }
                if self.campaign_rules >= CampaignRules::DeathBlasts {
                    game.world.enable_death_blasts()?;
                }
                if self.campaign_rules >= CampaignRules::FungalInfection {
                    game.world.enable_fungal_monsters()?;
                }
                if self.campaign_rules >= CampaignRules::CorpseDecay {
                    game.world.enable_corpse_decay()?;
                }
                if self.campaign_rules >= CampaignRules::NativeActors {
                    if let Some(save) = self.bn_import {
                        save.apply_combat_conditions(&mut game.world)?;
                    }
                }
                let map_start = self.character.is_some_and(|o| o.map_start);
                if !map_start && !game.world.in_wave(crt_core::gates::W_CLI_STARTING_STYLES) {
                    starting_styles.clear();
                }
                let styles: Vec<_> = self
                    .bn_import
                    .into_iter()
                    .flat_map(crt_core::BnSave::martial_styles)
                    .chain(starting_styles.iter().map(String::as_str))
                    .collect();
                game.world
                    .enable_martial_arts(game.world.skill("unarmed"), &styles)?;
                if self
                    .bn_import
                    .is_some_and(crt_core::BnSave::keep_hands_free)
                {
                    game.world.set_keep_hands_free(true)?;
                }
                if self.campaign_rules >= CampaignRules::MartialTechniques {
                    game.world.enable_martial_techniques()?;
                    if self.campaign_rules >= CampaignRules::MartialSelection {
                        game.world.enable_martial_selection()?;
                        // The player of such a save starts with plain attacks and
                        // picks the moves, as `manual_combat_mode` of BN wants.
                        if self.bn_import.is_some_and(crt_core::BnSave::manual_combat) {
                            game.world.set_technique(None)?;
                        }
                        if self.campaign_rules >= CampaignRules::ShieldBlocks {
                            game.world.enable_equipment_blocks()?;
                            if self.campaign_rules >= CampaignRules::MartialConditions {
                                game.world.enable_martial_conditions()?;
                                if self.campaign_rules >= CampaignRules::TechniqueChecks {
                                    game.world.enable_technique_checks()?;
                                }
                            }
                        }
                    }
                }
                if let Some(style) = self
                    .bn_import
                    .and_then(crt_core::BnSave::selected_style)
                    .or_else(|| starting_styles.last().map(String::as_str))
                {
                    game.world.set_martial_style(Some(style))?;
                }
            }
            let calendar = campaign.calendar;
            if let Some(second) = beginning.cataclysm {
                game.world.set_cataclysm_start(second)?;
            }
            if !campaign.starts_away() {
                if let Some((kind, level)) = self.hazard {
                    game.world.add_field(game.world.player(), kind, level)?;
                }
            }
            if self.campaign_rules >= CampaignRules::Powers {
                campaign.powers = self.powers;
                self.powers.enable(
                    &mut game.world,
                    campaign.character.as_deref().context("missing character")?,
                    implants,
                    self.campaign_rules >= CampaignRules::ActiveMutations,
                )?;
                if self.powers.augmentation_kit {
                    game.stock_doses()?;
                }
            }
            if self.campaign_rules >= CampaignRules::FungalInfection {
                game.world.enable_fungal_infections()?;
            }
            if self.campaign_rules >= CampaignRules::Senses {
                if !game.world.senses_enabled() {
                    game.world.enable_senses(calendar)?;
                }
                if (game.scenario_world() || game.imported_world())
                    && game.world.in_wave(crt_core::gates::B_OWN_LIGHT)
                {
                    game.world.withhold_lamp()?;
                }
                if self.campaign_rules >= CampaignRules::NativeSpellStudy {
                    game.world.enable_passive_lights()?;
                }
                if self.campaign_rules >= CampaignRules::LayeredLabs {
                    game.world
                        .enable_layered_floors(game.campaign.as_ref().and_then(Campaign::stairs))?;
                }
            }
            if self.campaign_rules >= CampaignRules::Vehicles {
                game.world
                    .enable_vehicles(data.vehicle_catalog()?, calendar)?;
                if self.campaign_rules >= CampaignRules::Assembly {
                    game.world.enable_vehicle_assembly()?;
                }
                if self.campaign_rules >= CampaignRules::VehicleRefrigeration {
                    game.world.enable_vehicle_refrigeration()?;
                }
                if self.campaign_rules >= CampaignRules::CompartmentCooling {
                    game.world.enable_compartment_cooling()?;
                }
                if self.campaign_rules >= CampaignRules::VehicleCables {
                    game.world.enable_vehicle_cables()?;
                }
                if self.campaign_rules >= CampaignRules::TankLiquids {
                    game.world.enable_tank_liquids()?;
                }
            }
            let companions =
                nearby.is_some() || game.world.in_wave(crt_core::gates::ROBOT_NEW_GAMES);
            if self.campaign_rules >= CampaignRules::Community {
                if let Some(save) = nearby {
                    match maps.filter(|maps| maps.has_rules()) {
                        Some(maps) => save.populate_nearby_drawing(&mut game.world, maps, seed)?,
                        None => save.populate_nearby(&mut game.world)?,
                    }
                    game.populate_residents()?;
                    game.world.finish_start_observation()?;
                } else {
                    let opening = origin
                        .as_ref()
                        .filter(|_| self.quest_giver.is_none() && self.tutorial.is_none())
                        .map(|(scene, job)| scene.opening_missions(job, data))
                        .unwrap_or_default();
                    let primary = opening.first().map(|q| q.id.as_str());
                    if primary.is_some() && self.quest_id.is_some() {
                        ensure!(self.quest_id == primary, "changed starting mission");
                    }
                    game.start_community(
                        data,
                        self.quest_giver,
                        self.quest_id.or(primary),
                        opening.get(1).map(|q| q.id.as_str()),
                    )?;
                    if let Some((_, job)) = &origin {
                        let c = game.campaign.as_ref().context("missing campaign")?;
                        game.world.start_profession_followers(
                            &job.npcs,
                            seed,
                            c.stairs().map(|s| s.down),
                            c.starts_away(),
                        )?;
                    }
                }
                if self.campaign_rules >= CampaignRules::MissionDialogue {
                    game.world.enable_mission_dialogue(self.bn_import)?;
                } else if self.campaign_rules >= CampaignRules::MissionEvents {
                    game.world.enable_mission_events(self.bn_import)?;
                }
                if self.campaign_rules >= CampaignRules::MissionRewards {
                    game.world.enable_mission_rewards()?;
                }
                if self.campaign_rules >= CampaignRules::MissionPayment {
                    game.world.enable_mission_payments(seed)?;
                }
                if self.campaign_rules >= CampaignRules::MissionStanding {
                    game.world.enable_mission_standing(seed)?;
                }
                if self.campaign_rules >= CampaignRules::ScriptedRewards {
                    game.world.enable_scripted_rewards()?;
                }
                if self.campaign_rules >= CampaignRules::CompanionRewards {
                    game.world.enable_companion_rewards(self.bn_import)?;
                }
                if self.campaign_rules >= CampaignRules::TeacherSkills {
                    game.world.enable_teacher_skills(seed)?;
                }
                if self.campaign_rules >= CampaignRules::MissionTraining {
                    game.world.enable_mission_training()?;
                }
                if self.campaign_rules >= CampaignRules::StyleTraining {
                    game.world.enable_style_training()?;
                }
                if self.campaign_rules >= CampaignRules::SpellTraining
                    && data.spell_teachers_enabled()
                {
                    game.world.enable_spell_training()?;
                    if self.campaign_rules >= CampaignRules::BookSpellClasses {
                        game.world.enable_spellbook_classes()?;
                    }
                    if self.campaign_rules >= CampaignRules::BookPractice {
                        game.world.enable_book_practice()?;
                    }
                }
                if self.campaign_rules >= CampaignRules::NativeTraining {
                    if let Some(save) = nearby {
                        game.world.enable_native_training(save)?;
                    }
                }
                if self.campaign_rules >= CampaignRules::NativeSpellStudy {
                    if let Some(save) = nearby {
                        game.world.enable_native_spell_study(save)?;
                    }
                }
                if self.campaign_rules >= CampaignRules::PaidTraining {
                    game.world.enable_private_training()?;
                }
                if self.campaign_rules >= CampaignRules::ResumedTuition {
                    if let Some(save) = nearby {
                        game.world.enable_resumed_tuition(save)?;
                    }
                }
                if self.campaign_rules >= CampaignRules::MissionClaims {
                    game.world.enable_mission_claims()?;
                }
                if self.campaign_rules >= CampaignRules::NativeTracker {
                    if let Some(save) = nearby {
                        game.world
                            .enable_native_tracker(save.native_tracker_cabin(data, seed)?)?;
                        if self.campaign_rules >= CampaignRules::NativeHorde {
                            game.world
                                .enable_native_horde(save.native_horde_forest(data, seed)?, seed)?;
                        }
                        if self.campaign_rules >= CampaignRules::NativePacks {
                            game.world
                                .enable_native_packs(save.native_pack_sites(data, seed)?, seed)?;
                        }
                        if self.campaign_rules >= CampaignRules::NativeCity {
                            game.world.enable_native_city_jobs(
                                save.native_city_sites(seed),
                                save.native_city_name(seed),
                                seed,
                            )?;
                        }
                    }
                }
                if self.campaign_rules >= CampaignRules::NativeDogs {
                    game.world.enable_native_rescue_dogs()?;
                }
                if let Some(save) = nearby {
                    if self.campaign_rules >= CampaignRules::NativeCarriers {
                        game.world.enable_native_cat_carriers()?;
                    }
                    if self.campaign_rules >= CampaignRules::NativeCages {
                        game.world.enable_native_caged_animals(save)?;
                    }
                    if self.campaign_rules >= CampaignRules::NativeCatCapture {
                        game.world.enable_native_cat_capture(seed)?;
                    }
                }
                if companions {
                    if self.campaign_rules >= CampaignRules::NativeAnimalFollowers {
                        game.world.enable_native_animal_followers()?;
                    }
                    if self.campaign_rules >= CampaignRules::NativePetLeashes {
                        game.world.enable_native_pet_leashes()?;
                    }
                    if self.campaign_rules >= CampaignRules::NativePetOrders {
                        game.world.enable_native_pet_orders()?;
                    }
                    if self.campaign_rules >= CampaignRules::NativePetBags {
                        game.world.enable_native_pet_bags()?;
                    }
                    if self.campaign_rules >= CampaignRules::NativePetStorage {
                        game.world.enable_native_pet_storage()?;
                    }
                    if self.campaign_rules >= CampaignRules::NativePetStash {
                        game.world.enable_native_pet_stash()?;
                    }
                    if self.campaign_rules >= CampaignRules::NativePetStashActivity {
                        game.world.enable_native_pet_stash_activity()?;
                    }
                    if self.campaign_rules >= CampaignRules::NativePetStairs {
                        game.world.enable_native_pet_stairs()?;
                    }
                    if self.campaign_rules >= CampaignRules::NativePetArmor {
                        game.world.enable_native_pet_armor()?;
                    }
                    if self.campaign_rules >= CampaignRules::NativePetFeeding {
                        game.world.enable_native_pet_feeding()?;
                    }
                    if self.campaign_rules >= CampaignRules::NativePetPlay {
                        game.world.enable_native_pet_play()?;
                    }
                    if self.campaign_rules >= CampaignRules::NativePetTraining {
                        game.world.enable_native_pet_training()?;
                    }
                }
            }
            if self.wandering_hordes {
                game.world.enable_hordes()?;
            }
            if self.campaign_rules >= CampaignRules::Community {
                game.world.start_random_npcs(self.random_npcs, seed)?;
            }
            if self.campaign_rules >= CampaignRules::Traps {
                if game.campaign.as_ref().is_some_and(Campaign::starts_away) {
                    game.world.prepare_traps(seed)?;
                } else {
                    game.world.enable_traps(seed)?;
                }
                if self.campaign_rules >= CampaignRules::VehicleHazards {
                    game.world.enable_vehicle_hazards(seed)?;
                }
                if self.campaign_rules >= CampaignRules::TrapDeployment {
                    game.world.enable_trap_deployment(
                        game.recipes().context("missing trap tool data")?,
                    )?;
                }
                if self.campaign_rules >= CampaignRules::TrapEffects {
                    game.world.enable_trap_effects(seed)?;
                }
            }
            if self.campaign_rules >= CampaignRules::WebFields {
                game.world.enable_web_fields()?;
                if self.campaign_rules >= CampaignRules::ResidentWebs {
                    game.world.enable_resident_webs()?;
                }
                if self.campaign_rules >= CampaignRules::AnimalMounts {
                    let height = self
                        .bn_import
                        .and_then(crt_core::BnSave::base_height)
                        .or_else(|| self.character?.height_cm.map(u16::from))
                        .unwrap_or(175);
                    game.world.enable_animal_mounts(height)?;
                    if self.campaign_rules >= CampaignRules::AnimalCare {
                        game.world.enable_animal_care()?;
                    }
                    if self.campaign_rules >= CampaignRules::MountedTravel {
                        game.world.enable_mounted_travel()?;
                    }
                    if companions && self.campaign_rules >= CampaignRules::NativeMountFear {
                        game.world.enable_native_mount_fear()?;
                    }
                    if companions && self.campaign_rules >= CampaignRules::NativeMountStairs {
                        game.world.enable_native_mount_stairs()?;
                    }
                    if companions && self.campaign_rules >= CampaignRules::NativeMountedCombat {
                        game.world.enable_native_mounted_combat()?;
                    }
                    if companions && self.campaign_rules >= CampaignRules::NativePetPush {
                        game.world.enable_native_pet_push()?;
                    }
                    if companions && self.campaign_rules >= CampaignRules::NativeCompanions {
                        game.world.enable_native_companions()?;
                        if self.campaign_rules >= CampaignRules::NativeCompanionActions {
                            game.world.enable_native_companion_actions()?;
                            if self.campaign_rules >= CampaignRules::NativeRobotControls {
                                game.world.enable_native_robot_controls()?;
                                if self.campaign_rules >= CampaignRules::NativeRobotItems {
                                    game.world.enable_native_robot_items()?;
                                }
                            }
                        }
                    }
                }
            }
            if self.campaign_rules >= CampaignRules::MonsterGuns {
                game.world.enable_monster_guns()?;
            }
            if self.campaign_rules >= CampaignRules::RobotPulses {
                game.world.enable_robot_pulses(seed)?;
            }
            if let Some((scene, job)) = origin {
                let landing = game
                    .campaign
                    .as_ref()
                    .and_then(Campaign::stairs)
                    .map(|s| s.down);
                game.world
                    .apply_scenario_start(&scene, &job, seed, landing)?;
                game.world.apply_profession_start(&job)?;
            }
            if let Some(chapter) = self.tutorial {
                chapter.prepare(&mut game.world)?;
            }
            game.tell_known_recipes();
            if let Some(save) = nearby {
                game.start_imported_craft(save);
            }
            return Ok(game);
        }
        ensure!(
            self.clock == ClockStart::default(),
            "a custom calendar requires a campaign"
        );
        ensure!(
            self.sector.is_none()
                || (self.encounter.is_none() && self.survivor.is_some() && self.seed.is_some()),
            "a sector requires a survival valley"
        );
        if let Some(id) = self.encounter {
            return Mission::build_encounter(
                data,
                maps.context("missing encounter maps")?,
                id,
                self.seed.context("missing encounter seed")?,
                self.survivor.context("missing encounter survivor")?,
                self.pickup,
                self.weapon_wear,
            )?
            .with_rules(self);
        }
        if let Some(seed) = self.seed {
            let mut mission = Mission::prepare_valley(data, seed, self)
                .with_context(|| format!("generating valley seed {seed}"))?;
            if let Some(id) = self.sector {
                mission
                    .link_sector(maps.context("missing sector maps")?, id, self)
                    .with_context(|| format!("connecting sector {id} on seed {seed}"))?;
            }
            return Ok(mission);
        }
        let mut mission = Mission::new(data)?;
        self.pickup.configure(&mut mission.world);
        Ok(mission)
    }
}

#[derive(Clone)]
pub struct Encounter {
    pub id: String,
    pub seed: u64,
}

#[derive(Clone)]
pub struct Mission<'a> {
    pub(crate) compatibility: Option<std::sync::Arc<crate::compat::Compatibility>>,
    pub campaign: Option<Campaign<'a>>,
    pub world: World<'a>,
    pub injury_start: Option<InjuryStart>,
    pub valley: Option<Valley>,
    pub encounter: Option<Encounter>,
    pub sector: Option<std::sync::Arc<Mission<'a>>>,
    pub sector_battery: Option<Point>,
    pub survival: bool,
    pub battery: Point,
    pub relay: Point,
    pub limit: u64,
    pub phase: Phase,
    pub last: Option<(Outcome, u64)>,
    pub(crate) diary: Diary,
}

impl<'a> Mission<'a> {
    pub fn new(catalog: &'a Catalog) -> Result<Self> {
        let scenario: Scenario = serde_json::from_str(include_str!("../data/relay.json"))
            .context("reading the relay scenario")?;
        let map = scenario
            .map
            .build(catalog)
            .context("building the relay map")?;
        let Scenario {
            start,
            battery,
            relay,
            turn_limit,
            ..
        } = scenario;
        ensure!(turn_limit > 0, "empty time budget");
        ensure!(
            battery != relay && start != battery && start != relay,
            "overlapping objectives"
        );
        for (name, pos) in [("battery", battery), ("relay", relay)] {
            ensure!(
                map.at(pos).and_then(Cell::move_cost).is_some(),
                "{name} is on an invalid tile"
            );
        }
        let mut world = World::new(map, start)?;
        world.place_item(battery, Item::Battery, 1)?;
        Ok(Self {
            injury_start: None,
            compatibility: None,
            campaign: None,
            sector: None,
            sector_battery: None,
            world,
            valley: None,
            encounter: None,
            survival: false,
            battery,
            relay,
            limit: u64::from(turn_limit) * u64::from(MOVES_PER_TURN),
            phase: Phase::FindBattery,
            last: None,
            diary: Diary::default(),
        })
    }

    #[cfg(test)]
    pub fn valley(
        catalog: &'a Catalog,
        seed: u64,
        survivor: Option<Survivor>,
        requested_item: Option<&str>,
        pickup: PickupMode,
    ) -> Result<Self> {
        Self::build_valley(
            catalog,
            seed,
            survivor,
            requested_item,
            pickup,
            ShelterKit::Standard,
            WeaponWear::Normal,
        )
    }

    /// Replace the optional northern pair. Standard starts and their ids stay unchanged.
    #[cfg(test)]
    pub fn water_kit(
        catalog: &'a Catalog,
        seed: u64,
        survivor: Survivor,
        pickup: PickupMode,
    ) -> Result<Self> {
        Self::build_valley(
            catalog,
            seed,
            Some(survivor),
            None,
            pickup,
            ShelterKit::Water,
            WeaponWear::Normal,
        )
    }

    pub fn has_water_kit(&self) -> bool {
        self.valley
            .as_ref()
            .is_some_and(|valley| valley.kit == ShelterKit::Water)
    }

    pub fn has_armor_kit(&self) -> bool {
        self.valley
            .as_ref()
            .is_some_and(|valley| valley.kit == ShelterKit::Armor)
    }

    #[cfg(test)]
    pub(crate) fn build_valley(
        catalog: &'a Catalog,
        seed: u64,
        survivor: Option<Survivor>,
        requested_item: Option<&str>,
        pickup: PickupMode,
        kit: ShelterKit,
        weapon_wear: WeaponWear,
    ) -> Result<Self> {
        Start {
            seed: Some(seed),
            survivor,
            shelter_item: requested_item,
            pickup,
            kit,
            weapon_wear,
            ..Start::default()
        }
        .build(catalog, None)
    }

    fn prepare_valley(catalog: &'a Catalog, seed: u64, options: Start<'_>) -> Result<Self> {
        let Start {
            survivor,
            shelter_item: requested_item,
            pickup,
            kit,
            weapon_wear,
            ..
        } = options;
        ensure!(
            kit == ShelterKit::Standard || (survivor.is_some() && requested_item.is_none()),
            "a shelter kit requires survival without a separate shelter item"
        );
        let region = Overmap::new(seed);
        let start = region.landmark(Site::Shelter).context("no shelter")?;
        let battery = region.landmark(Site::Depot).context("no depot")?;
        let relay = region.landmark(Site::Tower).context("no tower")?;
        let homestead = options.campaign && options.campaign_rules >= CampaignRules::Settlement;
        let nearby = options.bn_import.filter(|s| s.has_world());
        let scenario = options.character.is_some_and(|o| o.map_start);
        let mut world = if let Some(save) = nearby {
            save.build_nearby_with_seed(catalog, seed)?
        } else {
            let mut map = if options.campaign && options.campaign_rules >= CampaignRules::Levels {
                region.generate_layered(catalog)?
            } else if homestead {
                region.generate_homestead(catalog)?
            } else {
                region.generate(catalog)?
            };
            if options.campaign
                && options
                    .campaign_rules
                    .wave()
                    .is_some_and(crt_core::Wave::hunts_residents)
            {
                region.close_shelter_curtains(&mut map, catalog)?;
            }
            let mut world = World::new(map, start)?;
            if !scenario {
                world.place_item(battery, Item::Battery, 1)?;
            }
            world
        };
        if let Some(wave) = options.campaign_rules.wave().filter(|_| options.campaign) {
            world.enable_wave(wave)?;
            world.set_single_layers(options.single_layers);
        }
        let survival = survivor.is_some();
        ensure!(
            survival || requested_item.is_none(),
            "shelter supplies require survival"
        );
        let (cache, shelter_item) = if let Some(player) = survivor {
            match options.bn_import {
                Some(save) => world.import_survivor(save)?,
                None => world.set_survivor(player)?,
            }
            if !homestead {
                world.set_charger(start)?;
            }
            world.set_weapon_wear(weapon_wear);
            if nearby.is_some() {
                if world.in_wave(crt_core::gates::B_IMPORT_SEED) {
                    world.seed_combat(seed);
                }
                (None, None)
            } else if scenario {
                // The selected BN map and profession supply their own gear
                // and occupants. Keep the combat stream independent of loot.
                world.seed_combat(seed);
                (None, None)
            } else {
                let cache = populate(&region, &mut world, catalog)?;
                let extra = stock_shelter(&mut world, catalog, requested_item, kit)?;
                (Some(cache), extra)
            }
        } else {
            (None, None)
        };
        pickup.configure(&mut world);
        let game = Self {
            world,
            injury_start: None,
            compatibility: None,
            campaign: None,
            sector: None,
            sector_battery: None,
            battery,
            relay,
            limit: 0,
            encounter: None,
            valley: Some(Valley {
                region,
                solution: Vec::new(),
                avoid_pickup: None,
                cache,
                shelter_item,
                kit,
            }),
            survival,
            phase: Phase::FindBattery,
            last: None,
            diary: Diary::default(),
        };
        game.with_rules(options)
    }

    /// Replay the starting equipment and both route legs using the actual
    /// injury rules. A wounded survivor may spend more time on every step.
    fn plan_valley(&mut self) -> Result<bool> {
        let valley = self.valley.as_mut().context("missing valley")?;
        let (shelter_item, kit) = (valley.shelter_item, valley.kit);
        let world = &self.world;
        let start = world.player();
        let seed = valley.region.seed();
        let (battery, relay) = (self.battery, self.relay);
        let mut trial = world.clone();
        let mut solution = Vec::new();
        if self.survival {
            if world.manual_pickup() {
                // The solver uses the same melee route even if the player
                // brought a kit. Leave those supplies on the shelter floor
                // to make room for the bat, coat and objective.
                if world.wielded_ranged().is_some() {
                    for item in world.instances().filter(|it| it.position.is_none()) {
                        let action = Action::Drop {
                            id: item.id,
                            count: item.count,
                            position: start,
                        };
                        if !matches!(trial.apply(action), Outcome::Dropped(_)) || trial.hp() == 0 {
                            return Ok(false);
                        }
                        solution.push(action);
                    }
                }
                // Both squares are reachable from the start. With no bag the first
                // usable weapon and jacket go directly into their equipment slots.
                for item in [Item::Bat, Item::Jacket] {
                    collect(&mut trial, &mut solution, item)?;
                    if trial.hp() == 0 {
                        return Ok(false);
                    }
                }
            } else {
                use Direction::{East, West};
                for action in [
                    Action::Step(West),
                    Action::ToggleGear(Item::Bat),
                    Action::Step(East),
                    Action::Step(East),
                    Action::ToggleGear(Item::Jacket),
                    Action::Step(West),
                ] {
                    trial.apply(action);
                    if trial.hp() == 0 {
                        return Ok(false);
                    }
                    solution.push(action);
                }
            }
            ensure!(
                trial.player() == start && trial.bat_equipped() && trial.jacket_equipped(),
                "could not collect shelter gear on seed {seed}"
            );
        }
        // The vest goes under the jacket. Move into reach of both eastern
        // squares to pick it up even when automatic collection is disabled.
        if world.combat_enabled() {
            let east = Action::Step(Direction::East);
            trial.apply(east);
            solution.push(east);
            if trial.hp() == 0 {
                return Ok(false);
            }
            collect(&mut trial, &mut solution, Item::Kevlar)?;
            let west = Action::Step(Direction::West);
            trial.apply(west);
            solution.push(west);
            if trial.hp() == 0 {
                return Ok(false);
            }
        }
        // Use an adjacent supply stack for an open cut before leaving
        // the shelter. The same treatment rolls are replayed in live play.
        if let Some(wound) = self.injury_start.and_then(|options| options.wound) {
            let bleeding = |w: &World| {
                w.injuries()
                    .is_some_and(|h| h.part(wound.part).bleeding > 0)
            };
            if bleeding(&trial) && trial.count(Item::Bandage) == 0 {
                collect(&mut trial, &mut solution, Item::Bandage)?;
            }
            while bleeding(&trial) && trial.count(Item::Bandage) > 0 {
                let action = Action::Treat(wound.part.main());
                if trial.apply(action) != Outcome::Bandaged {
                    break;
                }
                solution.push(action);
            }
        }
        if trial.hp() == 0 {
            return Ok(false);
        }
        // Keep a winning route and its checkpoint time budget unchanged. If
        // auto-pickup of the optional northern pair killed the survivor, retry
        // from the same initial state with that square excluded from A*.
        let setup = solution.len();
        let mut avoid_pickup = None;
        if !walk_to_relay(&mut trial, &mut solution, battery, relay, seed, None)? {
            let overloaded = !world.manual_pickup()
                && (shelter_item.is_some_and(|kind| trial.count(kind) > 0)
                    || (kit == ShelterKit::Armor
                        && trial
                            .inventory()
                            .any(|(i, _)| matches!(i, Item::Dynamic(_)))))
                && trial.load().speed() < MOVES_PER_TURN;
            if !overloaded {
                return Ok(false);
            }
            avoid_pickup = start.neighbor(Direction::North);
            trial = world.clone();
            solution.truncate(setup);
            for &action in &solution {
                trial.apply(action);
            }
            if !walk_to_relay(
                &mut trial,
                &mut solution,
                battery,
                relay,
                seed,
                avoid_pickup,
            )? {
                return Ok(false);
            }
        }
        ensure!(
            trial.count(Item::Battery) == 1,
            "route missed the battery on seed {seed}"
        );
        // Allow 40% for navigation and round up to a whole game second.
        let rate = u64::from(MOVES_PER_TURN);
        let limit = (trial.elapsed_moves() * 7).div_ceil(5 * rate) * rate;
        self.limit = limit;
        valley.solution = solution;
        valley.avoid_pickup = avoid_pickup;
        Ok(true)
    }

    #[cfg(test)]
    pub fn with_injuries(self, start: Option<InjuryStart>) -> Result<Self> {
        self.with_rules(Start {
            injury_start: start,
            ..Start::default()
        })
    }

    /// Enable all selected rules before the trial used to price the route.
    fn with_rules(mut self, options: Start<'_>) -> Result<Self> {
        let ranged = options.ranged || options.ranged_kit.is_some();
        let combat = options.combat || ranged;
        let start = options
            .injury_start
            .or_else(|| combat.then(InjuryStart::default));
        let baseline =
            (start.is_some() && self.valley.is_some() && !options.campaign).then(|| self.clone());
        // Imported item tags must be applied to the exact physical copy
        // while constructing the starting inventory.
        if options.campaign
            && options.campaign_rules >= CampaignRules::GarmentSizing
            && !self.world.garment_sizing_enabled()
        {
            self.world
                .enable_repair_outcomes(options.seed.context("missing campaign seed")?)?;
            self.world.enable_tailoring_adjustments()?;
            self.world.enable_garment_sizing()?;
        }
        if options.campaign
            && options.campaign_rules >= CampaignRules::GunMods
            && !self.world.gun_mods_enabled()
        {
            self.world.prepare_gun_mods()?;
            if options.campaign_rules >= CampaignRules::AdvancedGunMods {
                self.world.prepare_advanced_gun_mods()?;
                if options.campaign_rules >= CampaignRules::BurstFire {
                    self.world.prepare_burst_fire()?;
                    if options.campaign_rules >= CampaignRules::GunReliability {
                        self.world.prepare_gun_reliability()?;
                    }
                }
            }
        }
        if options.campaign
            && options.campaign_rules >= CampaignRules::GunMaintenance
            && !self.world.gun_maintenance_enabled()
        {
            self.world.prepare_gun_maintenance()?;
            if options.campaign_rules >= CampaignRules::GunWear {
                self.world.prepare_gun_wear()?;
            }
        }
        if options.campaign && options.campaign_rules >= CampaignRules::ShieldBlocks {
            self.world.prepare_shields()?;
        }
        if options.campaign && options.campaign_rules >= CampaignRules::MartialConditions {
            self.world.prepare_fist_weapons()?;
        }
        if options.campaign && options.campaign_rules >= CampaignRules::Radiation {
            self.world.prepare_radiation_gear()?;
        }
        if options.campaign && options.campaign_rules >= CampaignRules::FungalInfection {
            self.world.prepare_filter_gear()?;
        }
        if let Some(save) = options.bn_import {
            if options.imports_respirators() {
                self.world.enable_environment(
                    save.calendar(),
                    options.seed.context("missing campaign seed")?,
                )?;
            }
            self.world
                .import_bn_with_implants(save, options.powers.kit_implants())?;
            if save.has_world() && save.includes_effect_symptoms() {
                self.world
                    .seed_effect_symptoms(options.seed.context("missing campaign seed")?)?;
            }
        } else if start.is_some() {
            self.world.enable_injuries()?;
        }
        if let Some(wound) = start.and_then(|s| s.wound) {
            ensure!(wound.damage > 0, "expected positive wound damage");
            self.world
                .injure_with(wound.part, wound.damage, wound.kind)?;
            ensure!(self.world.hp() > 0, "the starting wound would be fatal");
        }
        if combat && options.bn_import.is_none() {
            self.world.enable_combat()?;
        }
        if ranged && options.bn_import.is_none() {
            self.world.enable_ranged()?;
            if let Some(id) = options.ranged_kit {
                let catalog = self.world.map().catalog();
                ranged::equip_kit(&mut self.world, catalog, id)?;
            }
        }
        self.injury_start = start;
        if options.campaign {
            self.phase = Phase::Exploring;
            self.limit = u64::MAX;
            return Ok(self);
        }
        if self.valley.is_some() && !self.plan_valley()? {
            // Severe wounds can kill the solver even before it leaves the
            // shelter. Still let the player try. Price the original deadline
            // at the new walking pace, without advertising a winning route.
            let seed = self.seed().expect("valley seed");
            let mut healthy = baseline.with_context(|| format!("lethal route on seed {seed}"))?;
            ensure!(healthy.plan_valley()?, "lethal route on seed {seed}");
            let second = u64::from(MOVES_PER_TURN);
            let stride = self.world.movement_cost(MOVES_PER_TURN, false, false);
            let step = u64::from(self.world.elapsed_cost(stride));
            self.limit = (healthy.limit * step).div_ceil(second * second) * second;
            let valley = self.valley.as_mut().expect("valley");
            valley.avoid_pickup = healthy.valley.and_then(|v| v.avoid_pickup);
            valley.solution.clear();
        }
        Ok(self)
    }

    /// Explore a single populated sector. The initial position and every
    /// drop are generated again from the same map and seed on reload.
    pub fn build_encounter(
        data: &'a Catalog,
        maps: &MapLibrary,
        id: &str,
        seed: u64,
        survivor: Survivor,
        pickup: PickupMode,
        weapon_wear: WeaponWear,
    ) -> Result<Self> {
        let generated = maps.build_populated(data, id, seed)?;
        let world = World::from_encounter(generated, seed)
            .with_context(|| format!("starting encounter {id} on seed {seed}"))?;
        Self::from_local_world(world, id, seed, survivor, pickup, weapon_wear)
    }

    fn from_local_world(
        mut world: World<'a>,
        id: &str,
        seed: u64,
        survivor: Survivor,
        pickup: PickupMode,
        weapon_wear: WeaponWear,
    ) -> Result<Self> {
        world.set_survivor(survivor)?;
        world.set_weapon_wear(weapon_wear);
        pickup.configure(&mut world);
        Ok(Self {
            injury_start: None,
            compatibility: None,
            campaign: None,
            sector: None,
            sector_battery: None,
            encounter: Some(Encounter {
                id: id.to_owned(),
                seed,
            }),
            valley: None,
            survival: true,
            battery: world.player(),
            relay: world.player(),
            limit: 0,
            phase: Phase::Exploring,
            last: None,
            diary: Diary::default(),
            world,
        })
    }

    pub(crate) fn scenario_maps(&self) -> Option<&'a MapLibrary> {
        self.campaign
            .as_ref()
            .filter(|c| c.scenario_world)
            .map(|c| c.maps)
    }

    pub(crate) fn scenario_world(&self) -> bool {
        self.campaign.as_ref().is_some_and(|c| c.scenario_world)
    }

    /// A world that came from a save of Bright Nights.
    pub(crate) fn imported_world(&self) -> bool {
        self.campaign.as_ref().is_some_and(|c| c.is_imported())
    }

    /// Whether the player picks things up in the window of BN.
    pub(crate) fn pickup_window(&self) -> bool {
        self.scenario_world() || self.imported_world() && self.world.manual_pickup()
    }

    /// Whether a pickup asks the question of BN `handle_problematic_pickup`.
    /// The scenarios of CRT itself wear or refuse the item at once.
    pub(crate) fn asks_at_pickup(&self) -> bool {
        self.scenario_world() || self.imported_world()
    }

    pub fn seed(&self) -> Option<u64> {
        self.encounter
            .as_ref()
            .map(|e| e.seed)
            .or_else(|| self.world.scenario_seed())
            .or_else(|| self.valley.as_ref().map(|v| v.region.seed()))
    }

    /// Built-in gear already has its own inventory rows and key bindings.
    pub fn extra_item(&self) -> Option<Item> {
        self.valley
            .as_ref()?
            .shelter_item
            .filter(|i| matches!(i, Item::Dynamic(_)))
    }

    pub fn target(&self) -> Option<Point> {
        if self.phase.finished() {
            return None;
        }
        if self.in_sector() {
            return self.sector_battery.or_else(|| self.sector_gate());
        }
        if self.phase == Phase::FindBattery && self.sector_battery.is_some() {
            return self.sector_gate();
        }
        match self.phase {
            Phase::FindBattery => Some(self.battery),
            Phase::ReachRelay => Some(self.relay),
            Phase::Exploring | Phase::Transmitted | Phase::TimedOut | Phase::Dead => None,
        }
    }

    pub fn remaining(&self) -> u64 {
        self.limit.saturating_sub(self.world.elapsed_moves())
    }

    pub fn apply(&mut self, action: Action) {
        self.clear_work_reports();
        if self.phase.finished() {
            return;
        }
        let before = self.world.elapsed_moves();
        let outcome = match action {
            Action::Step(dir) if self.furniture_would_block(dir) => self.world.bump_furniture(dir),
            Action::Step(dir) if self.furniture_meets_border(dir) => {
                self.with_drawn_way(dir).lead_furniture(self, dir)
            }
            _ => self.world.apply(action),
        };
        let now = self.world.elapsed_moves();
        self.last = Some((outcome, now - before));
        if self.encounter.is_some() || self.campaign.is_some() {
            if self.world.hp() == 0 {
                self.phase = Phase::Dead;
            }
            return;
        }
        let moved_battery = match (action, outcome) {
            (Action::Drop { position, .. }, Outcome::Dropped(Item::Battery)) => Some(position),
            (Action::Throw { id, .. }, Outcome::Thrown) => self
                .world
                .instance(id)
                .filter(|it| it.kind == Item::Battery)
                .and_then(|it| it.position),
            _ => None,
        };
        if let Some(position) = moved_battery {
            if self.in_sector() {
                self.sector_battery = Some(position);
            } else {
                self.sector_battery = None;
                self.battery = position;
            }
            self.phase = Phase::FindBattery;
        }
        self.update_valley();
    }

    pub(crate) fn update_valley(&mut self) {
        let now = self.world.elapsed_moves();
        let player = self.world.player();
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
            return;
        }
        if self.campaign.is_some() || self.encounter.is_some() {
            return;
        }
        // A transmission that finishes on the last move still counts.
        if !self.in_sector()
            && now <= self.limit
            && player == self.relay
            && self.world.consume(Item::Battery)
        {
            self.phase = Phase::Transmitted;
        } else if now >= self.limit {
            self.phase = Phase::TimedOut;
        } else if self.world.count(Item::Battery) > 0 {
            self.sector_battery = None;
            self.phase = Phase::ReachRelay;
        }
    }
}

/// A lethal encounter can merit a detour. Structural routing errors must
/// still fail immediately, including a disagreement with the time estimate.
fn walk_to_relay(
    trial: &mut World,
    solution: &mut Vec<Action>,
    battery: Point,
    relay: Point,
    seed: u64,
    avoid: Option<Point>,
) -> Result<bool> {
    for target in [battery, relay] {
        let Some(route) = trial.walking_route_avoiding(target, avoid) else {
            // The estimate can itself be lethal if a wound keeps bleeding.
            // In that case the unwounded planner still verifies connectivity.
            ensure!(
                trial.injuries().is_some(),
                "seed {seed} has no route to {target:?}"
            );
            return Ok(false);
        };
        let mut expected = trial.elapsed_moves() + route.moves;
        for (index, &step) in route.steps.iter().enumerate() {
            // A target immune to the remaining weapons cannot be displaced.
            // Bound attempts so even a modded stalemate leaves play accessible.
            let mut attempts = 0;
            loop {
                attempts += 1;
                if trial.combat_enabled() && attempts > 128 {
                    return Ok(false);
                }
                // A hit can change stamina and therefore the cost of the next swing.
                let swing = trial.elapsed_cost(trial.attack_cost());
                let outcome = trial.apply(Action::Step(step));
                if trial.hp() == 0 {
                    return Ok(false);
                }
                ensure!(outcome != Outcome::Blocked, "blocked route on seed {seed}");
                solution.push(Action::Step(step));
                if !matches!(outcome, Outcome::Hit | Outcome::Killed | Outcome::Missed) {
                    break;
                }
                expected += u64::from(swing);
                // Losing a weapon can end an overburden penalty. Price the
                // unwalked steps from the new load, including this blocked step.
                if trial
                    .last_weapon_wear()
                    .is_some_and(|event| event.destroyed)
                {
                    let mut rest = trial.navigation_copy();
                    for &step in &route.steps[index..] {
                        rest.apply(Action::Step(step));
                    }
                    expected = rest.elapsed_moves();
                }
            }
        }
        ensure!(
            // Wounds and their recovery can alter the price on any step. In
            // that mode the trial's elapsed time determines the deadline.
            trial.player() == target
                && (trial.injuries().is_some() || trial.elapsed_moves() == expected),
            "route mismatch on seed {seed}"
        );
        if target == battery && trial.manual_pickup() {
            collect(trial, solution, Item::Battery)?;
            if trial.hp() == 0 {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Use the same transfer and equipment checks as live input, including time and retaliation.
fn collect(world: &mut World, solution: &mut Vec<Action>, kind: Item) -> Result<()> {
    let id = world
        .instances()
        .find(|it| it.kind == kind && it.position.is_some_and(|p| world.can_access_items(p)))
        .with_context(|| format!("no accessible {}", world.item_id(kind)))?
        .id;
    let action = Action::Pickup(id);
    let outcome = world.apply(action);
    ensure!(
        outcome == Outcome::PickedUp(kind),
        "cannot pick up {} ({outcome:?})",
        world.item_id(kind)
    );
    solution.push(action);
    if matches!(kind, Item::Bat | Item::Jacket | Item::Kevlar)
        && !world.instance(id).is_some_and(|it| it.equipped)
    {
        let equip = Action::ToggleInstance(id);
        world.apply(equip);
        solution.push(equip);
    }
    Ok(())
}

/// A partial mission catalog can omit the default pair. An explicit choice
/// must resolve, and the mission battery must remain unique to the depot.
fn stock_shelter(
    world: &mut World,
    catalog: &Catalog,
    requested: Option<&str>,
    kit: ShelterKit,
) -> Result<Option<Item>> {
    let square = world
        .player()
        .neighbor(Direction::North)
        .context("missing shelter floor")?;
    if kit == ShelterKit::Armor {
        for id in [
            "gloves_leather",
            "shield_wooden",
            "gauntlet_fencing",
            "steel_plate",
            "greatclub_wood",
        ] {
            let kind = catalog
                .item_kind(id)
                .with_context(|| format!("missing armor kit item {id}"))?;
            let usable = match id {
                "gloves_leather" | "gauntlet_fencing" => {
                    catalog.armor_stats(kind).is_some_and(|a| a.is_gloves())
                }
                "shield_wooden" => catalog.armor_stats(kind).is_some_and(|a| a.is_shield()),
                _ => catalog.weapon_stats(kind).is_some(),
            };
            ensure!(usable, "unusable armor kit item {id}");
            world.place_item(square, kind, 1)?;
        }
        return Ok(None);
    }
    if kit == ShelterKit::Water {
        let water = catalog
            .item_kind("water_clean")
            .context("missing water_clean")?;
        let bottle = world.place_single_by_id(square, "bottle_plastic")?;
        let bag = world.place_single_by_id(square, "bag_iv")?;
        ensure!(
            world.remaining_charges(bag, water) >= 2,
            "bag_iv must hold two charges of water_clean"
        );
        world
            .place_liquid(bottle, water, 2)
            .context("filling bottle_plastic with water_clean")?;
        return Ok(None);
    }
    let item = if let Some(id) = requested {
        catalog
            .item_kind(id)
            .with_context(|| format!("unknown shelter item {id:?}"))?
    } else if let Some(default) = catalog.item_kind("bat_metal_bolted") {
        default
    } else {
        return Ok(None);
    };
    ensure!(
        item != Item::Battery,
        "the mission battery must stay at the depot"
    );
    let units = if item == Item::Bandage {
        catalog.bandage().context("missing bandages")?.charges
    } else {
        1
    };
    for _ in 0..2 {
        world.place_item(square, item, units)?;
    }
    Ok(Some(item))
}

/// Each building has a guard just outside its main door. A zombie occupies one lane of
/// each bridge. Row-major spawn order also fixes the order of simultaneous enemy actions.
fn populate(region: &Overmap, world: &mut World, catalog: &Catalog) -> Result<Point> {
    let bandage = catalog
        .bandage()
        .context("survival requires the BN bandages definition")?;
    world.seed_combat(region.seed());
    // Both sides of the shelter's center row are clear in all four orientations.
    for (direction, gear) in [
        (Direction::West, Item::WEAPONS.as_slice()),
        (Direction::East, Item::ARMORS.as_slice()),
    ] {
        let mut pos = world.player();
        for &item in gear {
            pos = pos.neighbor(direction).context("missing shelter floor")?;
            world.place_item(pos, item, 1)?;
        }
    }
    let mut cabins = Vec::new();
    for y in 0..REGION_SIZE {
        for x in 0..REGION_SIZE {
            let sector = Point { x, y };
            let landscape = region
                .sector(sector)
                .context("missing valley sector")?
                .landscape;
            if let Some(square) = region.supply_square(sector) {
                world.place_item(square, Item::Bandage, bandage.charges)?;
                if landscape == Landscape::Building(Site::Cabin) {
                    cabins.push(square);
                }
            }
            let (position, kind) = match landscape {
                Landscape::Building(site) => {
                    let kind = if site == Site::Tower {
                        ZombieKind::Tough
                    } else {
                        ZombieKind::Basic
                    };
                    (region.doorstep(sector).context("missing doorstep")?, kind)
                }
                Landscape::Bridge => (
                    Point {
                        x: x * SECTOR_SIZE + SECTOR_SIZE / 2,
                        y: y * SECTOR_SIZE + SECTOR_SIZE / 2,
                    },
                    ZombieKind::Decayed,
                ),
                _ => continue,
            };
            if catalog.spawn_enabled(crt_core::SpawnKind::Monster, kind.id()) {
                world.spawn_enemy(position, kind)?;
            }
        }
    }
    // Use Manhattan distance from the start and break ties in sector order.
    let start = world.player();
    let cache = cabins
        .into_iter()
        .min_by_key(|p| start.x.abs_diff(p.x) + start.y.abs_diff(p.y))
        .context("no cabin supplies")?;
    let gear: ItemSource = serde_json::from_str(include_str!("../data/cabin_loot.json"))
        .context("reading the cabin equipment distribution")?;
    // A fresh stream keeps the draw independent of both terrain and combat.
    let loot = gear.generate(catalog, region.seed() ^ 0x6361_6269_6e73_0001)?;
    let [(id, count @ 1)] = loot.as_slice() else {
        anyhow::bail!("expected one spare piece of cabin equipment");
    };
    world.place_item_by_id(cache, id, *count)?;
    Ok(cache)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Checks: starting a new campaign with `stats_through_kills` enables
    /// `World::stat_growth()`, while vanilla `bn` and pre-gate `0.232.0` leave
    /// it disabled. Why: the mod sets `STATS_THROUGH_KILLS = true`, which new
    /// campaigns previously ignored. How: build a campaign through `Start::build`
    /// with both shipped mod plans and an earlier release wave.
    #[test]
    fn stats_through_kills_mod_enables_stat_growth_in_new_campaign() {
        let mods_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        let index = crt_core::mods::ModIndex::discover(&mods_root).unwrap();
        let build = |ids: &[&str], rules: CampaignRules| {
            let (data, maps) = index
                .resolve_existing(ids)
                .unwrap()
                .load_with_start_maps()
                .unwrap();
            let options = crt_core::character::CharacterOptions {
                name: Some("Kim".into()),
                scenario: "evacuee".into(),
                profession: "unemployed".into(),
                location: Some("sloc_shelter".into()),
                map_start: true,
                freeform: true,
                ..Default::default()
            };
            let start = Start {
                campaign: true,
                campaign_rules: rules,
                scenario_world: true,
                frontier_spawns: Some(false),
                seed: Some(42),
                character: Some(&options),
                survivor: Some(Survivor::new(&data)),
                ..Default::default()
            };
            start
                .build(&data, Some(&maps))
                .unwrap()
                .world
                .stat_growth()
                .is_some()
        };
        assert!(build(&["stats_through_kills"], CampaignRules::default()));
        assert!(!build(&["bn"], CampaignRules::default()));
        assert!(!build(
            &["stats_through_kills"],
            CampaignRules::of_release("0.232.0").unwrap()
        ));
    }

    /// What: CLI `--campaign` starts without `--scenario` (`map_start: false`)
    /// must grant starting martial art styles from professions (`fencer`,
    /// `mma_battle_angel`) and traits (`MARTIAL_ARTS`, `MARTIAL_ARTS2`,
    /// `MARTIAL_ARTS3`), matching `--scenario` (`map_start: true`), while
    /// pre-gate `0.284.0` saves keep their original style set and new runs
    /// round-trip through checkpoints. Why: #670 gated `starting_styles` on
    /// `options.map_start` in both `character/styles.rs` and `mission.rs`.
    /// How: build campaigns via `Start::build` across vanilla BN and `bn,MMA`,
    /// verify known and active styles, check `0.284.0` compatibility, and
    /// encode/decode a checkpoint.
    #[test]
    fn cli_campaign_without_scenario_grants_starting_martial_art_styles() {
        let (data, maps) = crate::client::tests::checkout();
        let build = |data: &'static Catalog,
                     maps: &'static MapLibrary,
                     profession: &str,
                     traits: &[&str],
                     map_start: bool,
                     rules: CampaignRules| {
            let options = crt_core::character::CharacterOptions {
                scenario: "evacuee".into(),
                profession: profession.into(),
                traits: traits.iter().map(|&t| t.to_owned()).collect(),
                freeform: true,
                map_start,
                ..Default::default()
            };
            let start = Start {
                campaign: true,
                campaign_rules: rules,
                seed: Some(42),
                character: Some(&options),
                survivor: Some(Survivor::new(data)),
                combat: true,
                ranged: true,
                ..Default::default()
            };
            start.build(data, Some(maps)).unwrap()
        };

        for (profession, traits, expected_style) in [
            ("fencer", &[][..], "style_fencing"),
            ("unemployed", &["MARTIAL_ARTS"][..], "style_karate"),
            ("unemployed", &["MARTIAL_ARTS2"][..], "style_boxing"),
            ("unemployed", &["MARTIAL_ARTS3"][..], "style_tiger"),
            ("unemployed", &["MARTIAL_ARTS4"][..], "style_centipede"),
        ] {
            let cli = build(
                data,
                maps,
                profession,
                traits,
                false,
                CampaignRules::default(),
            );
            assert!(
                cli.world.knows_style(expected_style),
                "CLI --campaign without --scenario missing {expected_style} for {profession}/{traits:?}"
            );
            assert_eq!(
                cli.world.martial_style().map(|s| s.id.as_str()),
                Some(expected_style)
            );

            let scenario = build(
                data,
                maps,
                profession,
                traits,
                true,
                CampaignRules::default(),
            );
            assert!(scenario.world.knows_style(expected_style));
            assert_eq!(
                scenario.world.martial_style().map(|s| s.id.as_str()),
                Some(expected_style)
            );
        }

        // Pre-gate 0.284.0 saves without map_start must not retroactively gain
        // starting styles, while map_start saves keep theirs.
        let legacy_rules = CampaignRules::of_release("0.284.0").unwrap();
        let legacy_cli = build(data, maps, "fencer", &[], false, legacy_rules);
        assert!(!legacy_cli.world.knows_style("style_fencing"));
        let legacy_scenario = build(data, maps, "fencer", &[], true, legacy_rules);
        assert!(legacy_scenario.world.knows_style("style_fencing"));

        // New CLI campaign with granted style must round-trip through checkpoint.
        let fencer_cli = build(data, maps, "fencer", &[], false, CampaignRules::default());
        let mut session = crate::controls::Session::new(fencer_cli);
        session.key('.').unwrap();
        let bytes = crate::checkpoint::encode(data, &session).unwrap();
        let reloaded = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        assert!(reloaded.mission.world.knows_style("style_fencing"));
        assert_eq!(
            reloaded
                .mission
                .world
                .martial_style()
                .map(|s| s.id.as_str()),
            Some("style_fencing")
        );

        // Modded MMA profession (`mma_battle_angel` -> `style_mma_panzer`).
        let mods_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        let index = crt_core::mods::ModIndex::discover(&mods_root).unwrap();
        let (mma_data, mma_maps) = index
            .resolve_existing(&["bn", "MMA"])
            .unwrap()
            .load_with_start_maps()
            .unwrap();
        for map_start in [false, true] {
            let options = crt_core::character::CharacterOptions {
                scenario: "evacuee".into(),
                profession: "mma_battle_angel".into(),
                freeform: true,
                map_start,
                ..Default::default()
            };
            let start = Start {
                campaign: true,
                campaign_rules: CampaignRules::default(),
                seed: Some(42),
                character: Some(&options),
                survivor: Some(Survivor::new(&mma_data)),
                combat: true,
                ranged: true,
                ..Default::default()
            };
            let mission = start.build(&mma_data, Some(&mma_maps)).unwrap();
            assert!(
                mission.world.knows_style("style_mma_panzer"),
                "mma_battle_angel (map_start={map_start}) missing style_mma_panzer"
            );
            assert_eq!(
                mission.world.martial_style().map(|s| s.id.as_str()),
                Some("style_mma_panzer")
            );
        }
    }
}
