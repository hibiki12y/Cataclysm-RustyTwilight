//! The valley shelter is part of the hand-built starting region. Other
//! residents come from BN's mapgen definitions for the actual visited floor.

use anyhow::{ensure, Context, Result};
use crt_core::{
    community::Goal,
    overmap::{Building, Site, Vertical},
    Catalog, Direction, Point,
};

use super::Mission;

impl<'a> Mission<'a> {
    pub(super) fn start_community(
        &mut self,
        data: &'a Catalog,
        quest_giver: Option<&str>,
        quest_id: Option<&str>,
        profession_visit: Option<&str>,
    ) -> Result<()> {
        let rules = data.community_catalog()?;
        let initial_seed = self.seed().context("missing campaign seed")?;
        let campaign = self.campaign.as_mut().context("missing campaign")?;
        let map_start = campaign.options.as_ref().is_some_and(|o| o.map_start);
        let reward_rules = campaign.rules >= super::CampaignRules::MissionRewards;
        let site_rules = campaign.rules >= super::CampaignRules::MissionSites;
        let giver_routes =
            campaign.rules >= super::CampaignRules::GiverRoutes && campaign.building.is_none();
        let opening = quest_giver
            .and_then(|id| rules.templates().get(id))
            .and_then(|npc| npc.mission.as_deref());
        let selected = quest_id.or_else(|| {
            if campaign.rules < super::CampaignRules::Objectives {
                return None;
            }
            let key = opening?;
            let mission = rules.missions().get(key)?;
            // Selecting a resident must prepare the same encounter and
            // follow-ups as selecting that resident's opening mission.
            // A separately requested building keeps its own placements.
            (giver_routes
                || matches!(mission.goal, Goal::Assignment(_))
                || (campaign.rules >= super::CampaignRules::MissionChains
                    && rules.needs_chain_route(key))
                || (campaign.rules >= super::CampaignRules::Necropolis
                    && crt_core::community::MissionDefinition::vault_resident(key) == quest_giver))
                .then_some(key)
        });
        let rules = if campaign.rules >= super::CampaignRules::BackBay {
            rules.clone().with_back_bay(selected, data)?
        } else {
            rules.clone()
        };
        let rules = if campaign.rules >= super::CampaignRules::CampUpgrades {
            rules.with_camp_upgrades(selected, data, campaign.maps)?
        } else {
            rules
        };
        let rules = if campaign.rules >= super::CampaignRules::FarmWorksites {
            rules.with_farm_worksites(selected, data, campaign.maps, initial_seed)?
        } else {
            rules
        };
        let rules = if self.world.in_wave(crt_core::gates::NPC_ISHERWOOD_RESCUE) {
            rules.with_cabin_rescue(selected, data, campaign.maps, initial_seed)?
        } else {
            rules
        };
        let rules = if campaign.rules >= super::CampaignRules::LumbermillWorksites {
            rules.with_lumbermill_worksites(selected, data, campaign.maps)?
        } else {
            rules
        };
        let rules = if self.world.in_wave(1) {
            rules.with_whole_ranch(selected, data, campaign.maps, initial_seed)?
        } else if campaign.rules >= super::CampaignRules::RanchWorks {
            rules.with_ranch_works(selected, data, campaign.maps, initial_seed)?
        } else {
            rules
        };
        let rules = if campaign.rules >= super::CampaignRules::SolarArray {
            rules.with_solar_array(selected, data)?
        } else {
            rules
        };
        let rules = if campaign.rules >= super::CampaignRules::RoofPermission {
            rules.with_roof_permission(selected, data, campaign.maps, initial_seed)?
        } else {
            rules
        };
        let rules = if campaign.rules >= super::CampaignRules::MissionStartSites {
            rules.with_mission_start_sites(selected, data, campaign.maps, initial_seed)?
        } else {
            rules
        };
        let rules = if campaign.rules >= super::CampaignRules::MissionIdentities {
            rules.with_mission_identities(selected)?
        } else {
            rules
        };
        let rules = if campaign.rules >= super::CampaignRules::DavePermissionOffer {
            rules.with_dave_permission_offer(selected, data, campaign.maps, initial_seed)?
        } else {
            rules
        };
        let rules = if self.world.in_wave(1) {
            rules.with_mission_land(campaign.maps)?
        } else {
            rules
        };
        let (rules, owner) = if campaign.rules < super::CampaignRules::Missions {
            (rules.legacy(), None)
        } else if let Some(id) = selected {
            let opening_job = rules
                .missions()
                .get(id)
                .filter(|_| map_start && quest_giver.is_none());
            let hunt = opening_job.is_some_and(|q| q.scenario_hunt());
            ensure!(
                campaign.building.is_none()
                    || hunt
                    || opening_job.is_some_and(|q| q.scenario_goal()),
                "field assignment needs its own site"
            );
            campaign.quest_id = Some(id.into());
            if hunt {
                (rules.with_scenario_hunt(id)?, None)
            } else if giver_routes && opening == Some(id) {
                // More than one resident can offer the same opening job.
                // Prepare the route by ID, but keep the chosen resident.
                let (prepared, _) =
                    rules.with_mission_chains(id, None, data, campaign.maps, initial_seed)?;
                (prepared, None)
            } else if campaign.rules >= super::CampaignRules::MissionChains {
                rules.with_mission_chains(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if campaign.rules >= super::CampaignRules::HubElevator {
                rules.with_hub_elevator(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if campaign.rules >= super::CampaignRules::LabRooms {
                rules.with_lab_rooms(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if campaign.rules >= super::CampaignRules::DialogueModifiers {
                rules.with_dialogue_modifiers(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if campaign.rules >= super::CampaignRules::Anomaly {
                rules.with_anomaly(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if campaign.rules >= super::CampaignRules::Photonics {
                rules.with_photonics(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if campaign.rules >= super::CampaignRules::RobofacConvoy {
                rules.with_robofac_convoy(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if campaign.rules >= super::CampaignRules::HospitalBlood {
                rules.with_hospital_blood(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if campaign.rules >= super::CampaignRules::LabRoutes {
                rules.with_lab_routes(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if campaign.rules >= super::CampaignRules::Necropolis {
                rules.with_necropolis(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if campaign.rules >= super::CampaignRules::SupplyDrop {
                rules.with_supply_drop(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if campaign.rules >= super::CampaignRules::RanchProspectus {
                rules.with_ranch_prospectus(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if campaign.rules >= super::CampaignRules::OfficeTower {
                rules.with_office_tower(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if campaign.rules >= super::CampaignRules::MissionTerminals {
                rules.with_mission_terminals(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if campaign.rules >= super::CampaignRules::MissionEncounters {
                rules.with_mission_encounters(id, quest_giver, data, campaign.maps, initial_seed)?
            } else if site_rules {
                rules.with_mission_sites(id, quest_giver, data, campaign.maps, initial_seed)?
            } else {
                let (r, g) = if reward_rules {
                    rules.with_mission(id, quest_giver)?
                } else {
                    rules.with_assignment(id, quest_giver)?
                };
                (r, Some(g))
            }
        } else if campaign.rules >= super::CampaignRules::MissionChains {
            (rules.standard_chains()?, None)
        } else {
            (rules.standard(), None)
        };
        let quest_giver = owner.as_deref().or(quest_giver).filter(|_| {
            !selected
                .and_then(|id| rules.missions().get(id))
                .is_some_and(|q| q.underground_issuer())
        });
        self.world.enable_community(&rules)?;
        let route = selected
            .and_then(|id| rules.missions().get(id))
            .filter(|q| {
                site_rules
                    && (q.scenario_goal()
                        || map_start && q.scenario_hunt()
                        || q.uses_mission_route())
            });
        if let Some(q) = route {
            if q.scenario_goal() || map_start && q.scenario_hunt() {
                self.world.start_scenario_mission(&q.id)?;
            }
            if let Some(visit) = profession_visit {
                self.world.start_profession_mission(visit)?;
            }
            if campaign.scenario_world {
                self.world.plan_opening_missions()?;
                return self.populate_residents();
            }
            // The starting building, if any, already occupies the first
            // region east of the surface. Append each mission in BN order.
            let mut x = if campaign.building.is_some() { 2 } else { 1 };
            for id in std::iter::once(q.id.as_str()).chain(profession_visit) {
                for area in Building::mission_route(data, campaign.maps, &rules, id, initial_seed)?
                {
                    let region = crt_core::overmap::RegionCoord::new(x, 0);
                    let section = std::sync::Arc::new(area);
                    if region == Building::REGION {
                        if let Some((at, tower)) =
                            section.cabin_rescue(data, campaign.maps, &rules)?
                        {
                            campaign.field_route.insert(at, std::sync::Arc::new(tower));
                        }
                        campaign.quest_site = Some(section.clone());
                    }
                    campaign.field_route.insert(region, section);
                    x += 1;
                }
            }
        }
        if campaign.scenario_world {
            return self.populate_residents();
        }
        let home = self
            .valley
            .as_ref()
            .and_then(|v| v.region.landmark(Site::Shelter))
            .context("missing shelter")?;
        const RESIDENT: &str = "NPC_evac_shelter_survivor";
        let resident = quest_giver.unwrap_or(RESIDENT);
        if let Some(id) = quest_giver {
            let template = rules.templates().get(id).context("unknown quest giver")?;
            let quest = template
                .mission
                .as_ref()
                .and_then(|id| rules.missions().get(id))
                .context("NPC has no mission offer")?;
            ensure!(
                !template.hostile
                    && !rules.factions()[&template.faction].hostile
                    && quest.goal != crt_core::community::Goal::Unsupported,
                "NPC cannot offer a playable mission"
            );
            let seed = self.seed().context("missing campaign seed")?;
            let campaign = self.campaign.as_mut().context("missing campaign")?;
            campaign.quest_giver = Some(id.into());
            // An explicit building keeps its normal placement. Otherwise
            // reserve the first real map named by this chain in the east.
            if campaign.building.is_none() && route.is_none() {
                let mut seen = std::collections::BTreeSet::new();
                let mut current = Some(quest);
                while let Some(q) = current.filter(|q| seen.insert(q.id.as_str())) {
                    if reward_rules && q.mission_item_site().is_some() {
                        let section = std::sync::Arc::new(Building::mission_item_section(
                            data,
                            campaign.maps,
                            q,
                            seed,
                        )?);
                        campaign.quest_site = Some(section.clone());
                        campaign.field_route.insert(Building::REGION, section);
                        break;
                    }
                    match &q.goal {
                        Goal::Assignment(_) => {
                            use crt_core::overmap::RegionCoord;
                            let sites = data.site_catalog()?;
                            let mut x = 1;
                            let mut next = Some(q);
                            let mut visited = std::collections::BTreeSet::new();
                            while let Some(step) = next.filter(|v| visited.insert(v.id.as_str())) {
                                if matches!(step.goal, Goal::Assignment(_)) {
                                    ensure!(x <= 16, "too many field sites");
                                    let area = std::sync::Arc::new(Building::assignment(
                                        data,
                                        campaign.maps,
                                        &sites,
                                        step,
                                        seed,
                                    )?);
                                    if x == 1 {
                                        campaign.quest_site = Some(area.clone());
                                    }
                                    campaign.field_route.insert(RegionCoord::new(x, 0), area);
                                    x += 1;
                                    if campaign.rules >= super::CampaignRules::MissionEvents {
                                        if let Some(Goal::Visit(map)) =
                                            step.assigned_visit(&rules).map(|d| &d.goal)
                                        {
                                            ensure!(x <= 16, "too many field sites");
                                            let hub = Building::quest_section(
                                                data,
                                                campaign.maps,
                                                map,
                                                seed,
                                            )?;
                                            campaign.field_route.insert(
                                                RegionCoord::new(x, 0),
                                                std::sync::Arc::new(hub),
                                            );
                                            x += 1;
                                        }
                                    }
                                }
                                if reward_rules && step.mission_item_site().is_some() {
                                    ensure!(x <= 16, "too many mission sites");
                                    let area = Building::mission_item_section(
                                        data,
                                        campaign.maps,
                                        step,
                                        seed,
                                    )?;
                                    campaign
                                        .field_route
                                        .insert(RegionCoord::new(x, 0), std::sync::Arc::new(area));
                                    x += 1;
                                }
                                next = step
                                    .followup
                                    .as_ref()
                                    .and_then(|id| rules.missions().get(id));
                            }
                            break;
                        }
                        Goal::Visit(map) | Goal::Person { map, .. } => {
                            let site = match &q.goal {
                                Goal::Person {
                                    site: Some(name), ..
                                } => {
                                    let sites = data.site_catalog()?;
                                    let building =
                                        Building::new(&sites, data, campaign.maps, name, seed)?;
                                    ensure!(
                                        building.elevations().any(|z| building
                                            .sections(z)
                                            .is_some_and(|ss| ss.iter().any(|s| &s.map == map))),
                                        "missing quest section {map}"
                                    );
                                    building
                                }
                                _ => Building::quest_section(data, campaign.maps, map, seed)?,
                            };
                            campaign.quest_site = Some(std::sync::Arc::new(site));
                            break;
                        }
                        Goal::Unsupported => break,
                        _ => current = q.followup.as_ref().and_then(|id| rules.missions().get(id)),
                    }
                }
            }
        }
        // BN starts put the opening resident near the actual character.
        // A selected quest giver still needs the original mission placement.
        if rules.templates().contains_key(resident)
            && (quest_giver.is_some() || !self.character_options().is_some_and(|o| o.map_start))
        {
            let world = &mut self.world;
            let square = [
                // Leave the southwest work area and southeast bench free.
                Direction::East,
                Direction::NorthEast,
                Direction::SouthWest,
                Direction::SouthEast,
                Direction::West,
                Direction::South,
                Direction::NorthWest,
                Direction::North,
            ]
            .into_iter()
            .filter_map(|dir| home.neighbor(dir))
            .find(|&at| {
                at != world.player()
                    && world.map().standing_cost(at).is_some()
                    && world
                        .map()
                        .at(at)
                        .is_some_and(|c| !Vertical::Down.available(c) && !Vertical::Up.available(c))
                    && !world.monsters().iter().any(|m| m.position == at)
            })
            .context("no free shelter resident tile")?;
            world.spawn_npc(resident, square)?;
            // The valley uses a hand-built river palette and has no BN
            // harvest groups. Put the physical quest supplies on its shore.
            // Both scavengers can ask for the same twenty stalks.
            if (resident == RESIDENT || giver_routes)
                && data.item_kind("cattail_stalk").is_some()
                && (!reward_rules
                    || rules.templates()[resident].mission.as_deref()
                        == Some("MISSION_LEARN_ABOUT_CATTAIL_JELLY"))
            {
                let map = world.map();
                let bank = (1..map.height() - 1)
                    .flat_map(|y| (1..map.width() - 1).map(move |x| Point { x, y }))
                    .filter(|&p| {
                        map.at(p).is_some_and(|c| c.terrain.id == "t_water_sh")
                            && map.standing_cost(p).is_some()
                    })
                    .min_by_key(|p| (p.x.abs_diff(home.x) + p.y.abs_diff(home.y), p.y, p.x));
                if let Some(at) = bank {
                    world.place_item_by_id(at, "cattail_stalk", 20)?;
                }
            }
        }
        self.populate_residents()?;
        // A character starting on a BN map gets that map's vehicles and
        // the one granted by the selected scenario or profession.
        if self.world.vehicles_enabled() && !self.character_options().is_some_and(|o| o.map_start) {
            let region = &self.valley.as_ref().context("missing valley")?.region;
            let bike = region
                .shelter_parking()
                .context("missing shelter parking")?;
            let dir = if bike.x > home.x {
                Direction::East
            } else {
                Direction::West
            };
            // The home mechanic can reclaim both end frames from a pedal
            // bicycle. All its components must still be removed with tools.
            let salvage = self.world.vehicle_assembly_enabled()
                && self.character().is_some_and(|p| p.profession == "mechanic");
            let model = if salvage {
                "bicycle"
            } else {
                "bicycle_electric"
            };
            if self.world.spawn_vehicle(model, bike, dir, 60).is_ok() {
                if salvage && data.item_kind("hacksaw").is_some() {
                    self.world.place_single_by_id(bike, "hacksaw")?;
                }
                // Keep a tool at the saddle, within reach from either side.
                if data.item_kind("screwdriver").is_some() {
                    self.world.place_single_by_id(bike, "screwdriver")?;
                }
            }
            self.park_roadside_vehicle()?;
            self.world.finish_start_observation()?;
        }
        Ok(())
    }

    /// Prefer the east road, leaving room to walk through the gate.
    /// If a generated obstacle occupies a mount, try the next lane or road.
    fn park_roadside_vehicle(&mut self) -> Result<()> {
        let seed = self.seed().context("missing campaign seed")?;
        for (dir, inward) in [
            (Direction::East, Direction::West),
            (Direction::West, Direction::East),
            (Direction::South, Direction::North),
            (Direction::North, Direction::South),
        ] {
            let Some(mut p) = self.region_exit(dir) else {
                continue;
            };
            for distance in 1..=11 {
                let Some(next) = p.neighbor(inward) else {
                    break;
                };
                p = next;
                if distance < 5 {
                    continue;
                }
                let car = self.world.spawn_stocked_vehicle("car", p, dir, 60, seed)?;
                if car.is_some() {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    pub(super) fn populate_residents(&mut self) -> Result<()> {
        if !self.world.community_enabled() {
            return Ok(());
        }
        let campaign = self
            .campaign
            .as_ref()
            .context("community outside a campaign")?;
        let native = self.world.scenario_sections();
        let sections = native.as_deref().or_else(|| {
            campaign
                .building_at(self.region_coord())
                .and_then(|building| building.sections(self.world.elevation()))
        });
        let seed = self.seed().context("missing campaign seed")?;
        self.world.populate_residents(sections, seed)?;
        if self.world.vehicles_enabled() {
            self.world.populate_vehicle_sections(sections, seed)?;
        }
        Ok(())
    }
}
