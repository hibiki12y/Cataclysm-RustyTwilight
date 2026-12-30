//! Mission-specific data outside the reusable simulation snapshot.

use anyhow::{ensure, Context, Result};
use crt_core::{Catalog, Item, Outcome, Point, WorldSnapshot};
use serde::{Deserialize, Serialize};

use super::{Checkpoint, Session};
use crate::controls::{CommunityInput, CommunityReport, Notice};
use crate::messages::{History, Message};
use crate::mission::{CampaignRules, Mission, Phase};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MissionState {
    world: WorldSnapshot,
    phase: Phase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    craft_report: Option<crt_core::crafting::CraftReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    homestead_report: Option<crate::controls::HomesteadReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    community_report: Option<crate::controls::CommunityReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cat_report: Option<crt_core::community::CatReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vehicle_report: Option<crate::controls::VehicleFeedback>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tactics_report: Option<crate::controls::TacticsReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    powers_report: Option<crate::controls::PowersReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    work_report: Option<crt_core::crafting::WorkReport>,
    /// The report of any other action, written with `Session::tell`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message: Option<Message>,
    /// The same for `Session::announce`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    notice: Option<Message>,
    /// A save from before 0.209.0 has none and reads as an empty history.
    #[serde(default, skip_serializing_if = "History::is_empty")]
    messages: History,
    #[serde(default, skip_serializing_if = "crate::mission::Diary::is_empty")]
    diary: crate::mission::Diary,
    #[serde(default, skip_serializing_if = "crate::safe_mode::SafeMode::is_empty")]
    safe_mode: crate::safe_mode::SafeMode,
    #[serde(
        default,
        skip_serializing_if = "crate::controls::ScenarioControls::is_empty"
    )]
    scenario_controls: crate::controls::ScenarioControls,
    #[serde(default, skip_serializing_if = "crate::map_notes::MapNotes::is_empty")]
    map_notes: crate::map_notes::MapNotes,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    overmap_route: Option<crate::controls::campaign::route::OvermapRoute>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    learned: std::collections::BTreeSet<String>,
    battery: Point,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sector_battery: Option<Point>,
    /// The tutorial lessons that were shown.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    lessons: std::collections::BTreeSet<String>,
    last: Option<(Outcome<String>, u64)>,
    /// When an action without an outcome began. Only the news that [`dated`]
    /// looks for need it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    began: Option<u64>,
    committed: usize,
}

/// Whether the world holds news with a time of its own: a storm, a conjured
/// item that vanished or a tool that went out. The screen tells of them if they
/// came with the last action.
fn dated(world: &crt_core::World) -> bool {
    world.storm_report().is_some()
        || !world.faded_items().is_empty()
        || !world.stopped_tools().is_empty()
}

/// The resident can offer a successor immediately after either response.
/// Check the original assignment and the action time in the world's history.
fn valid_mission_claim(game: &Mission, report: &CommunityReport) -> bool {
    let world = &game.world;
    let Some(at) = world.elapsed_moves().checked_sub(report.moves) else {
        return false;
    };
    let recorded = world.last_mission_claim(report.id).filter(|c| c.at == at);
    let Some(claim) = &report.claim else {
        return report.input != CommunityInput::ClaimVictory && recorded.is_none();
    };
    if report.input != CommunityInput::ClaimVictory
        || !game
            .campaign
            .as_ref()
            .is_some_and(|c| c.rules >= CampaignRules::MissionClaims)
        || recorded != Some(claim)
    {
        return false;
    }
    let Some(def) = world.mission_definition(&claim.mission) else {
        return false;
    };
    if claim.success {
        report.completed.as_deref() == Some(claim.mission.as_str())
            && report.learned == def.recipes
            && (report.received == 0) == def.rewards.is_empty()
            && world.mission_report_line(&claim.mission) == Some(report.message.as_str())
    } else {
        report.completed.is_none()
            && report.learned.is_empty()
            && report.received == 0
            && if world.npc(report.id).is_some_and(|n| n.hostile) {
                report.message.is_empty()
            } else {
                report.message == def.success_lie
            }
    }
}

impl MissionState {
    pub(super) fn world_wave(&self) -> Option<crt_core::Wave> {
        self.world.wave()
    }

    pub(super) fn capture(session: &Session, committed: usize) -> Result<Self> {
        let game = &session.mission;
        let last = game
            .last
            .map(|(action, cost)| -> Result<_> {
                let event = action.try_map_item(|item| -> Result<String> {
                    Ok(game.world.item_id(item).to_owned())
                })?;
                Ok((event, cost))
            })
            .transpose()?;
        Ok(Self {
            world: game.world.snapshot()?,
            phase: game.phase,
            craft_report: game.craft_report().cloned(),
            homestead_report: game.homestead_report().cloned(),
            community_report: game.community_report().cloned(),
            cat_report: game.cat_report(),
            vehicle_report: game.vehicle_report().copied(),
            tactics_report: game.campaign.as_ref().and_then(|c| c.tactics_report),
            powers_report: game.campaign.as_ref().and_then(|c| c.powers_report.clone()),
            work_report: game.work_report().cloned(),
            message: session.report.clone(),
            notice: session.announced.clone(),
            messages: session.history.clone(),
            diary: game.diary.clone(),
            safe_mode: session.safe_mode.clone(),
            scenario_controls: session.scenario_controls.clone(),
            map_notes: session.map_notes.clone(),
            overmap_route: session.overmap_route.clone(),
            learned: game.learned_recipes().cloned().unwrap_or_default(),
            battery: game.battery,
            sector_battery: game.sector_battery,
            lessons: game.tutorial().map(|t| t.seen.clone()).unwrap_or_default(),
            last,
            began: Some(session.action_start()).filter(|&at| {
                game.last.is_none() && dated(&game.world) && at < game.world.elapsed_moves()
            }),
            committed,
        })
    }

    pub(super) fn messages(&self) -> impl Iterator<Item = &Message> {
        self.message.iter().chain(&self.notice)
    }

    pub(super) fn restore<'a>(
        &self,
        session: &mut Session<'a>,
        saved: &Checkpoint,
        data: &'a Catalog,
    ) -> Result<()> {
        let initial = &session.initial;
        let initial_zone = initial.world.initial_zone_id();
        let sector = initial.sector.as_ref();
        ensure!(
            initial
                .world
                .zone_map(initial_zone)
                .and_then(|map| map.at(self.battery))
                .is_some(),
            "invalid saved battery coordinates"
        );
        if let Some(position) = self.sector_battery {
            ensure!(
                sector.is_some_and(|s| s.world.map().at(position).is_some())
                    && self
                        .world
                        .visited_zones()
                        .any(|id| Some(id) == initial.sector_id()),
                "invalid saved sector battery"
            );
        }
        let game = &mut session.mission;
        // Session startup may have populated visible neighbors. A save
        // supplies its own exact set, including saves made before preloading.
        if initial.scenario_world() {
            game.world = initial.world.clone();
        }
        game.restore_refuge(&self.world)?;
        game.redraw_native_areas(&self.world)?;
        let tutorial = initial.tutorial().is_some();
        let opts = crt_core::parallel::Options::new(crt_core::parallel::PoolKind::Batch);
        let prepared_campaign = match game
            .campaign
            .as_ref()
            .filter(|c| !tutorial && !c.is_imported())
        {
            Some(campaign) => {
                let ids: Vec<_> = self
                    .world
                    .visited_zones()
                    .filter(|&id| id != initial_zone)
                    .collect();
                if ids.len() > 1 && opts.threads > 1 {
                    let results = crt_core::parallel::par_map_indexed(&ids, opts, |_, &id| {
                        campaign.prepare_restore_region(data, id)
                    });
                    let mut map: std::collections::BTreeMap<&str, std::collections::VecDeque<_>> =
                        std::collections::BTreeMap::new();
                    for (&id, res) in ids.iter().zip(results) {
                        map.entry(id).or_default().push_back(res);
                    }
                    Some(map)
                } else {
                    None
                }
            }
            None => None,
        };
        let mut prepared_campaign = prepared_campaign;
        game.world.restore_snapshot(&self.world, |id| {
            if tutorial {
                return initial.tutorial_floor(data, id);
            }
            if let Some(campaign) = &mut game.campaign {
                let mut region = if let Some(res) = prepared_campaign
                    .as_mut()
                    .and_then(|m| m.get_mut(id))
                    .and_then(std::collections::VecDeque::pop_front)
                {
                    campaign.commit_restore_region(res?)?
                } else {
                    campaign.restore_region(data, id)?
                };
                // Only the original landing was cleared, even if the
                // survivor has since moved to another floor.
                if campaign.protect_start && id == initial.world.active_zone() {
                    region.clear_starting_monsters(initial.world.player())?;
                }
                return Ok(region);
            }
            ensure!(initial.sector_id() == Some(id), "unknown saved zone {id}");
            Ok(sector.context("missing linked sector")?.world.clone())
        })?;
        if let Some(campaign) = &game.campaign {
            // Native scenario areas use the adjacency and floor checks in
            // restore_snapshot instead of the legacy campaign road network.
            if !initial.scenario_world() {
                campaign.validate(&campaign.tunneled(&game.world))?;
            }
            game.world.validate_resident_zones()?;
            game.world.validate_vehicle_zones()?;
            if tutorial {
                let zones: std::collections::BTreeSet<_> = game.world.visited_zones().collect();
                ensure!(
                    zones.contains(initial_zone)
                        && zones
                            .iter()
                            .all(|&z| z == initial_zone || z == crate::mission::tutorial::BASEMENT),
                    "invalid tutorial floors"
                );
            } else if game.levels_enabled() {
                game.world.validate_site_zones(campaign.stairs())?;
                if let Some(start) = campaign
                    .start_site
                    .as_ref()
                    .and_then(|s| s.building.as_ref())
                {
                    start.validate(&game.world)?;
                }
            }
        }
        ensure!(
            [
                self.work_report.is_some(),
                self.craft_report.is_some(),
                self.homestead_report.is_some(),
                self.community_report.is_some(),
                self.cat_report.is_some(),
                self.vehicle_report.is_some(),
                self.tactics_report.is_some(),
                self.powers_report.is_some(),
                self.message.is_some(),
                self.last.is_some(),
            ]
            .into_iter()
            .filter(|&present| present)
            .count()
                <= 1,
            "conflicting action reports"
        );
        game.restore_work(self.work_report.clone(), &self.learned)?;
        game.restore_craft(self.craft_report.clone())?;
        let now = game.world.elapsed_moves();
        if let Some(hit) = game.world.wheel_hit() {
            ensure!(
                self.vehicle_report.is_some_and(
                    |r| r.id == hit.vehicle && r.input == crate::controls::VehicleInput::Drive
                ),
                "wheel contact without drive report"
            );
        }
        if let Some(report) = self.vehicle_report {
            use crate::controls::VehicleInput;
            let v = game
                .world
                .vehicle(report.id)
                .context("invalid reported vehicle")?;
            ensure!(
                v.zone == game.world.active_zone()
                    && report.moves > 0
                    && report.moves <= now
                    && (report.input == VehicleInput::Drive
                        || (!report.collision && report.moved == 0))
                    && (report.input.transfer() || report.transferred == 0)
                    && report.valid_cable(&game.world)
                    && report.valid_tank(&game.world, v)
                    && (!report.interrupted || report.input.work() && report.produced == 0)
                    && (report.ignition.is_none()
                        || report.input == VehicleInput::Drive
                            && game.world.in_wave(crt_core::gates::VEH_IGNITION))
                    && (report.produced == 0
                        || match report.input {
                            // Clips come off before the first sweep. An impact
                            // or map edge can still leave the driver in place.
                            VehicleInput::Drive =>
                                game.world.vehicle_cables_enabled()
                                    && !game.world.vehicle_has_cables(report.id)
                                    && game
                                        .world
                                        .boarded_vehicle()
                                        .is_some_and(|v| v.id == report.id)
                                    && {
                                        // The power cables of a parting vehicle, to
                                        // the grid too. A tower drops those of both
                                        // ends, and its line if it snaps.
                                        let grid = game.world.imported_grid_cables();
                                        let cars = game.world.vehicles().count();
                                        report.produced < cars + grid
                                            || (report.produced + 2 <= 2 * cars + grid
                                                && (game
                                                    .world
                                                    .vehicle_tows()
                                                    .iter()
                                                    .any(|t| t.tower == report.id)
                                                    || game.world.instances().any(|i| {
                                                        i.position.is_some()
                                                            && game.world.is_tow_cable(i.id)
                                                    })))
                                    },
                            VehicleInput::Remove | VehicleInput::Fold | VehicleInput::Cables =>
                                report.produced == 1,
                            _ => false,
                        })
                    && (!report.input.assembly() || game.world.vehicle_assembly_enabled())
                    && match report.cooler {
                        Some(part) =>
                            report.input == VehicleInput::Coolers
                                && game.world.compartment_cooling_enabled()
                                && crate::controls::VehicleMenu::coolers(&game.world, v.id)
                                    .any(|h| h.part == part && h.working),
                        None => report.input != VehicleInput::Coolers,
                    }
                    && (report.input == VehicleInput::Fold) == v.folded_item.is_some(),
                "invalid vehicle report"
            );
            game.campaign
                .as_mut()
                .context("no vehicle campaign")?
                .vehicle_report = Some(report);
        }
        if let Some(report) = self.cat_report {
            ensure!(game.world.valid_cat_report(report), "invalid cat report");
            game.campaign
                .as_mut()
                .context("no cat campaign")?
                .cat_report = Some(report);
        }
        // Before 0.219.0 a hallucination that vanished left an empty report.
        let vanished = |r: &&crate::controls::CommunityReport| {
            r.moves == 0 && game.world.npc(r.id).is_some_and(|n| !n.alive())
        };
        if let Some(report) = self.community_report.as_ref().filter(|r| !vanished(r)) {
            let npc = game.world.npc(report.id).context("invalid reported NPC")?;
            let unpaid = report.input == CommunityInput::Volunteer;
            let training = report.input == CommunityInput::Train;
            let request = report.input == CommunityInput::AskTraining;
            let private = report.input == CommunityInput::PrivateLesson;
            let done = unpaid
                || report.input == CommunityInput::Complete
                || report.claim.as_ref().is_some_and(|claim| claim.success)
                || (training && report.completed.is_some());
            let negotiated = report.input.negotiation()
                && game.world.supply_drop().is_some_and(|drop| {
                    let choice = if report.input == CommunityInput::Persuade {
                        crt_core::community::Approach::Persuade
                    } else {
                        crt_core::community::Approach::Intimidate
                    };
                    drop.scavenger == report.id
                        && drop.last().is_some_and(|(kind, at)| {
                            kind == choice && Some(at) == now.checked_sub(report.moves)
                        })
                        && report.received == usize::from(drop.issued.is_some())
                });
            let prospectus = report.input == CommunityInput::Talk
                && report.received == 1
                && game.world.ranch().is_some_and(|r| {
                    r.foreman == report.id
                        && r.issued_at == now.checked_sub(report.moves)
                        && r.issued.is_some()
                });
            let writ = report.input == CommunityInput::Talk && report.received == 1
                && game.world.npcs().any(|giver| {
                    matches!(giver.quest.as_ref().and_then(|q|q.evidence.as_ref()),
                        Some(crt_core::community::QuestEvidence::Writ{ merchant, issued_at, zone, .. })
                            if *merchant == report.id && Some(*issued_at) == now.checked_sub(report.moves)
                                && zone == game.world.active_zone())
                });
            let valid_message = if !valid_mission_claim(game, report) {
                false
            } else if report.claim.is_some() {
                true
            } else if game.world.mission_variables().is_none() {
                report.message.is_empty()
            } else {
                match report.input {
                    CommunityInput::Dave(choice) => {
                        now.checked_sub(report.moves).is_some_and(|at| {
                            game.world
                                .confirms_dave_reply(report.id, choice, at, &report.message)
                        })
                    }
                    CommunityInput::Complete
                    | CommunityInput::Volunteer
                    | CommunityInput::Train
                        if done =>
                    {
                        report
                            .completed
                            .as_deref()
                            .and_then(|id| game.world.mission_report_line(id))
                            .is_some_and(|line| line == report.message)
                    }
                    CommunityInput::Accept | CommunityInput::Abandon => npc.quests().any(|q| {
                        use crt_core::community::QuestStatus;
                        game.world.mission_definition(&q.id).is_some_and(|d| {
                            if report.input == CommunityInput::Accept {
                                q.accepted_at == now.checked_sub(report.moves)
                                    && d.events.accepted == report.message
                            } else {
                                q.status == QuestStatus::Failed
                                    && d.events.failure == report.message
                            }
                        })
                    }),
                    CommunityInput::Talk => {
                        game.world
                            .roof_approval_message(report.id)
                            .unwrap_or_default()
                            == report.message
                    }
                    _ => report.message.is_empty(),
                }
            };
            ensure!(
                valid_message
                    && npc.zone == game.world.active_zone()
                    && (!npc.hostile || report.claim.as_ref().is_some_and(|claim| !claim.success))
                    && report.moves > 0
                    && report.moves <= now
                    && !matches!(
                        report.input,
                        CommunityInput::Mission | CommunityInput::Teach
                    )
                    && (!report.input.negotiation() || negotiated)
                    && (report.input != CommunityInput::Talk
                        || prospectus
                        || writ
                        || game.world.npcs().any(|giver| {
                            use crt_core::community::{FieldProgress, QuestEvidence};
                            match giver.quest.as_ref().and_then(|q| q.evidence.as_ref()) {
                                Some(QuestEvidence::Person {
                                    npc, spoken: true, ..
                                }) => *npc == report.id,
                                Some(QuestEvidence::Field {
                                    progress: FieldProgress::Dialogue { agreed, .. },
                                    ..
                                }) => agreed.contains(&report.id),
                                _ => false,
                            }
                        }))
                    && (report.completed.is_some() == done)
                    && (request == game.world.just_requested_training())
                    && (training || private || !game.world.just_studied())
                    && (!(private || request)
                        || now.checked_sub(report.moves).is_some_and(|at| game
                            .world
                            .confirms_private_training(report.id, at, request)))
                    && (!training
                        || now
                            .checked_sub(report.moves)
                            .is_some_and(|at| game.world.confirms_lesson(report.id, at, done)))
                    && report.completed.as_deref().map_or(true, |key| now
                        .checked_sub(report.moves)
                        .is_some_and(|at| game
                            .world
                            .confirms_mission_payment(report.id, key, at, unpaid, training)))
                    && report
                        .completed
                        .as_ref()
                        .map_or(true, |id| npc.completed.contains(id))
                    && (done || report.learned.is_empty())
                    && report
                        .learned
                        .iter()
                        .all(|r| game.world.learned_from_npcs(r))
                    && (report.received == 0
                        || negotiated
                        || prospectus
                        || writ
                        || done
                        || matches!(report.input, CommunityInput::Accept | CommunityInput::Buy)
                        // A lesson that was paid in a trade of goods.
                        || report.input == CommunityInput::PrivateLesson
                            && crate::controls::deals(&game.world)),
                "invalid community report"
            );
            game.campaign
                .as_mut()
                .context("no community campaign")?
                .community_report = Some(report.clone());
        }
        if let Some(report) = &self.powers_report {
            ensure!(report.valid(&game.world), "invalid ability report");
            game.campaign.as_mut().context("no campaign")?.powers_report = Some(report.clone());
        }
        if let Some(report) = self.tactics_report {
            ensure!(report.valid(&game.world), "invalid tactics report");
            game.campaign
                .as_mut()
                .context("no campaign")?
                .tactics_report = Some(report);
        }
        if let Some(report) = self.homestead_report {
            use crate::controls::HomesteadInput;
            let nearby = |p: Point| {
                let player = game.world.player();
                game.world.map().at(p).is_some()
                    && p.x.abs_diff(player.x).max(p.y.abs_diff(player.y)) == 1
            };
            ensure!(
                game.world.settlement_enabled()
                    && (if report.input == HomesteadInput::Deploy {
                        if report.completed {
                            game.world.confirms_deployment(report.target, report.moves)
                        } else {
                            game.world.trap_event().is_some_and(|e| {
                                e.position == report.target
                                    && e.monster.is_none()
                                    && e.outcome == crt_core::TrapOutcome::Triggered
                            })
                        }
                    } else if report.input == HomesteadInput::Disarm {
                        use crt_core::TrapOutcome::{Disarmed, Failed, Misfire};
                        game.world.trap_event().is_some_and(|e| {
                            e.zone.is_none()
                                && e.position == report.target
                                && matches!(e.outcome, Disarmed | Failed | Misfire)
                                && report.completed == (e.outcome == Disarmed)
                        })
                    } else if report.input == HomesteadInput::Wire {
                        report.target == game.world.player() && report.completed && report.moves > 0
                    } else if report.input == HomesteadInput::Descend {
                        report.target == game.world.player()
                            && game.campaign.as_ref().is_some_and(|c| c.building.is_some())
                    } else {
                        // A telepad under a site that was taken down can
                        // throw the survivor away from it.
                        nearby(report.target)
                            || report.reclaimed.is_some()
                                && game.world.trap_event().is_some_and(|e| {
                                    e.position == report.target
                                        && e.effect == Some(crt_core::TrapEffect::Teleported)
                                })
                    })
                    && match report.winch {
                        Some(result) => {
                            use crt_core::community::WinchResult::*;
                            report.input == HomesteadInput::Gate
                                && game.ranch_winch(report.target)
                                && report.moves > 0
                                && report.completed == result.completed()
                                && match result {
                                    Opened => game.world.ranch_gate_open() == Some(true),
                                    Closed => game.world.ranch_gate_open() == Some(false),
                                    Blocked | Interrupted => true,
                                }
                        }
                        None =>
                            report.input != HomesteadInput::Gate || !game.ranch_winch(report.target),
                    }
                    && report.reclaimed.map_or(true, |_| {
                        report.input == HomesteadInput::Build
                            && !report.completed
                            && game.world.build_site_gone(report.target)
                    })
                    && report.input.available(game)
                    && report.input != HomesteadInput::Inspect
                    && report.moves <= now
                    && (report.input == HomesteadInput::Move) == report.destination.is_some()
                    && report
                        .destination
                        .map_or(true, |d| nearby(d) && d != report.target)
                    && (report.input == HomesteadInput::Harvest) == (report.harvested > 0)
                    && (report.leftovers == 0
                        || report.input == HomesteadInput::Build
                            && report.completed
                            && game
                                .world
                                .in_wave(crt_core::gates::ITEMS_DECONSTRUCTION_CONDITIONS))
                    && report.takedown.map_or(true, |t| {
                        game.world.takedowns().next().is_some()
                            && report.input == HomesteadInput::Build
                            && report.completed
                            && t.valid()
                    }),
                "invalid homestead report"
            );
            game.campaign
                .as_mut()
                .context("no settlement")?
                .homestead_report = Some(report);
        }
        let valid = if game.world.hp() == 0 {
            self.phase == Phase::Dead
        } else if game.encounter.is_some() || game.campaign.is_some() {
            self.phase == Phase::Exploring
        } else if self.phase == Phase::Transmitted {
            !game.in_sector() && game.world.player() == game.relay && now <= game.limit
        } else if now >= game.limit {
            self.phase == Phase::TimedOut
        } else if game.world.count(Item::Battery) > 0 {
            self.phase == Phase::ReachRelay
        } else {
            self.phase == Phase::FindBattery
        };
        ensure!(valid, "saved mission phase is inconsistent with the world");
        game.battery = self.battery;
        game.sector_battery = self.sector_battery;
        let seen = self.lessons.clone();
        ensure!(
            seen.iter()
                .all(|id| crate::view::tutorial::LESSONS.iter().any(|l| l.id == id)),
            "unknown tutorial lesson"
        );
        let lessons_on = game.lessons_on();
        match game.campaign.as_mut().and_then(|c| c.tutorial.as_mut()) {
            Some(tutorial) => {
                ensure!(
                    seen.is_empty() || lessons_on,
                    "tutorial lessons without their rules"
                );
                tutorial.seen = seen;
            }
            None => ensure!(seen.is_empty(), "lessons without a tutorial"),
        }
        game.phase = self.phase;
        game.last = self
            .last
            .clone()
            .map(|(action, cost)| -> Result<_> {
                ensure!(cost <= now, "invalid saved action duration");
                let outcome = action.try_map_item(|id| {
                    data.item_kind(&id)
                        .or_else(|| {
                            Item::ALL
                                .into_iter()
                                .find(|kind| kind.builtin_id() == Some(id.as_str()))
                        })
                        .with_context(|| format!("unknown saved action item {id}"))
                })?;
                Ok((outcome, cost))
            })
            .transpose()?;
        ensure!(
            self.began.map_or(true, |at| {
                at < now && game.last.is_none() && dated(&game.world)
            }),
            "invalid start of the last action"
        );
        if let Some(id) = saved.legacy_pickup {
            ensure!(
                game.last == Some((Outcome::NoStorage, 0))
                    && !game.phase.finished()
                    && super::was_unwearable(session, id),
                "invalid legacy pickup"
            );
        }
        session.legacy_pickup = saved.legacy_pickup;
        session.report = self
            .message
            .clone()
            .filter(|message| message.visible(&session.mission.world));
        session.resume_clock(self.began);
        session.announced = self.notice.clone();
        session.notice = self.notice.clone().map(Notice::Kept);
        session.history = self.messages.restore(now)?;
        ensure!(
            self.diary.is_empty() || session.mission.world.in_wave(crt_core::gates::MISC_DIARY),
            "diary requires its rule wave"
        );
        self.diary.validate()?;
        session.mission.diary = self.diary.clone();
        ensure!(
            self.safe_mode.is_empty()
                || session.mission.world.in_wave(crt_core::gates::UI_SAFE_MODE),
            "safe mode requires newer rules"
        );
        session.safe_mode = self.safe_mode.restore()?;
        self.scenario_controls.validate(&session.mission)?;
        session.scenario_controls = self.scenario_controls.clone();
        session.ask_interrupted();
        ensure!(
            (self.map_notes.is_empty() && self.overmap_route.is_none())
                || session
                    .mission
                    .world
                    .in_wave(crt_core::gates::UI_OVERMAP_TRAVEL),
            "overmap travel requires its rule wave"
        );
        self.map_notes.validate()?;
        ensure!(
            !self.map_notes.has_marks() || session.mission.scenario_world(),
            "overmap marks require a scenario world"
        );
        if let Some(route) = &self.overmap_route {
            route.validate(&session.mission)?;
        }
        session.map_notes = self.map_notes.clone();
        session.overmap_route = self.overmap_route.clone();
        session.restore_commands(&saved.actions, self.committed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        checkpoint::{self, checksum, FileContents},
        tests::catalog,
    };

    fn save() -> FileContents {
        let mut session = Session::new(crate::mission::Mission::new(catalog()).unwrap());
        session.replay("..").unwrap();
        serde_json::from_slice(&checkpoint::encode(catalog(), &session).unwrap()).unwrap()
    }

    fn restore(mut file: FileContents) -> Result<Session<'static>> {
        file.checksum = checksum(&serde_json::to_vec(&file.game)?);
        checkpoint::decode(&serde_json::to_vec(&file)?, catalog())
    }

    /// Recompute the checksum after each edit so an invalid phase, clock,
    /// objective or feedback boundary reaches the actual consistency checks.
    #[test]
    fn invalid_metadata_with_a_valid_checksum_is_rejected() {
        for change in [
            (|s: &mut MissionState| s.phase = Phase::Transmitted) as fn(&mut MissionState),
            |s| s.phase = Phase::TimedOut,
            |s| s.phase = Phase::Exploring,
            |s| s.phase = Phase::Dead,
            |s| s.battery.x = u16::MAX,
            |s| s.sector_battery = Some(s.battery),
            |s| s.last.as_mut().unwrap().1 = 201,
            |s| s.began = Some(0),
            |s| {
                s.last = None;
                s.began = Some(0);
            },
            |s| s.committed = 3,
            |s| s.last = Some((Outcome::PickedUp("unknown_test_item".to_owned()), 1)),
        ] {
            let mut file = save();
            change(file.game.state.as_mut().unwrap());
            assert!(restore(file).is_err());
        }
    }

    /// Use the real campaign, then recompute the checksum after each edit.
    /// Reject menu rows outside the live list, a report with impossible
    /// products, a forged mode and a second simultaneous action report.
    #[test]
    fn tactics_checkpoint_checks_the_restored_menu_and_feedback() {
        use crate::mission::Start;
        let (data, maps) = crate::client::tests::checkout();
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(crt_core::Survivor::new(data)),
            ..Default::default()
        };
        let mut session = Session::new(start.build(data, Some(maps)).unwrap());
        session.replay("@s1.@m").unwrap();
        let bytes = checkpoint::encode(data, &session).unwrap();
        assert!(checkpoint::decode_with_maps(&bytes, data, maps).is_ok());
        for edit in [
            (|c: &mut Checkpoint| c.tactics.as_mut().unwrap().index = usize::MAX)
                as fn(&mut Checkpoint),
            |c| c.tactics = None,
            |c| c.mode = crate::controls::Mode::Move,
            |c| {
                c.state
                    .as_mut()
                    .unwrap()
                    .tactics_report
                    .as_mut()
                    .unwrap()
                    .products = 1
            },
            |c| c.state.as_mut().unwrap().last = Some((Outcome::Waited, 0)),
        ] {
            let mut file: FileContents = serde_json::from_slice(&bytes).unwrap();
            edit(&mut file.game);
            file.checksum = checksum(&serde_json::to_vec(&file.game).unwrap());
            assert!(
                checkpoint::decode_with_maps(&serde_json::to_vec(&file).unwrap(), data, maps)
                    .is_err()
            );
        }
    }

    /// A take-apart report is saved with its numbers, and one that no job
    /// could leave is refused. Why: a checkpoint stores the report. How: give
    /// the report of a real campaign a note, then break one rule at a time.
    #[test]
    fn a_takedown_report_is_saved_and_checked() {
        use crate::controls::{HomesteadInput, TakedownNote};
        use crate::mission::Start;
        use crt_core::TakedownFailure;
        let (data, maps) = crate::client::tests::checkout();
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(crt_core::Survivor::new(data)),
            ..Default::default()
        };
        let mut session = Session::new(start.build(data, Some(maps)).unwrap());
        session.replay("|7v.").unwrap();
        let bytes = checkpoint::encode(data, &session).unwrap();
        type Edit = fn(&mut crate::controls::HomesteadReport);
        let load = |edit: Edit| {
            let mut file: FileContents = serde_json::from_slice(&bytes).unwrap();
            let state = file.game.state.as_mut().unwrap();
            let report = state.homestead_report.as_mut().unwrap();
            report.input = HomesteadInput::Build;
            report.takedown = Some(TakedownNote {
                placed: 12,
                above: 3,
                lost: 1,
                failed: None,
            });
            edit(report);
            file.checksum = checksum(&serde_json::to_vec(&file.game).unwrap());
            checkpoint::decode_with_maps(&serde_json::to_vec(&file).unwrap(), data, maps)
        };
        let restored = load(|_| {}).unwrap();
        let note = restored.mission.homestead_report().unwrap().takedown;
        assert_eq!(note.map(|n| (n.placed, n.above, n.lost)), Some((12, 3, 1)));
        let edits: [Edit; 3] = [
            |r| r.input = HomesteadInput::Switch,
            |r| r.completed = false,
            |r| r.takedown.as_mut().unwrap().failed = Some(TakedownFailure::NoBlock),
        ];
        for edit in edits {
            let error = load(edit).err().unwrap();
            assert!(
                format!("{error:#}").contains("invalid homestead report"),
                "{error:#}"
            );
        }
    }

    /// Re-checksum both setting changes and roster edits. Neither opening
    /// a campaign nor changing its save revision can silently add a horde.
    #[test]
    fn horde_choice_and_seeded_roster_must_agree() {
        use crate::mission::{CampaignRules, Start};
        let (data, maps) = crate::client::tests::checkout();
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(crt_core::Survivor::new(data)),
            ..Default::default()
        };
        let open = |s: Start| Session::new(s.build(data, Some(maps)).unwrap());
        for (rules, enabled) in [
            (CampaignRules::Traps, false),
            (CampaignRules::Hordes, false),
            (CampaignRules::Hordes, true),
        ] {
            let session = open(Start {
                campaign_rules: rules,
                wandering_hordes: enabled,
                ..start
            });
            let bytes = checkpoint::encode(data, &session).unwrap();
            let load = |b: &[u8]| checkpoint::decode_with_maps(b, data, maps);
            let restored = load(&bytes).unwrap();
            assert_eq!(restored.mission.world.hordes_enabled(), enabled);
            assert_eq!(checkpoint::encode(data, &restored).unwrap(), bytes);
            for edit in 0..if enabled { 4 } else { 1 } {
                let mut raw: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                let game = &mut raw["game"];
                match edit {
                    0 => game["wandering_hordes"] = (!enabled).into(),
                    1 => game["version"] = "0.59.0".into(),
                    2 => {
                        game["state"]["world"]["lifecycle"]["hordes"]["packs"][0]["interest"] =
                            101.into()
                    }
                    _ => game["state"]["world"]["lifecycle"]["hordes"] = serde_json::Value::Null,
                }
                let mut file: FileContents = serde_json::from_value(raw).unwrap();
                file.checksum = checksum(&serde_json::to_vec(&file.game).unwrap());
                assert!(load(&serde_json::to_vec(&file).unwrap()).is_err());
            }
        }
        assert!(Start {
            campaign_rules: CampaignRules::Traps,
            wandering_hordes: true,
            ..start
        }
        .build(data, Some(maps))
        .is_err());
    }

    /// Clear the optional command tail while keeping the live state intact.
    /// A restore must not simulate the missing turns or lose the last cost.
    #[test]
    fn state_does_not_depend_on_replaying_the_command_tail() {
        let mut file = save();
        file.game.actions.clear();
        file.game.state.as_mut().unwrap().committed = 0;
        let mut resumed = restore(file).unwrap();
        assert_eq!(resumed.commands(), "");
        assert_eq!(resumed.mission.world.elapsed_moves(), 200);
        assert_eq!(resumed.mission.last, Some((Outcome::Waited, 100)));
        resumed.replay(".").unwrap();
        assert_eq!(resumed.mission.world.elapsed_moves(), 300);
        assert_eq!(resumed.commands(), ".");
    }
}
