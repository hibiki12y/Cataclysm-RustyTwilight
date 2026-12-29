//! Physical equipment and the finite recording job at the ambush site.
use super::MissionDefinition;
use crate::{Catalog, MapLibrary};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;
pub(super) const JOB: &str = "MISSION_ROBOFAC_INTERCOM_2";
pub(super) const PROTOTYPE: &str = "MISSION_ROBOFAC_INTERCOM_1";
const KIT: &str = "mind_splicer";
const CARD: &str = "data_card";
const FILE: &str = "mind_scan_robofac";

#[derive(Clone, Debug, Serialize)]
pub(super) struct FactoryPlan {
    convoy: Value,
    wrecks: Vec<Wreck>,
}
impl MissionDefinition {
    pub(super) fn prepare_convoy(
        &mut self,
        data: &Catalog,
        maps: &MapLibrary,
        seed: u64,
    ) -> Result<()> {
        let end = self
            .site
            .factory_end
            .clone()
            .context("missing convoy return")?;
        ensure!(
            self.supplies.len() == 2
                && self
                    .supplies
                    .iter()
                    .zip([KIT, CARD])
                    .all(|(g, name)| g.item == name && g.count == 1 && g.container.is_none()),
            "invalid convoy supply sequence"
        );
        for item in [KIT, CARD] {
            ensure!(
                end["effect"]
                    .as_array()
                    .is_some_and(|effects| effects.iter().any(|e| e["u_sell_item"] == item)),
                "missing convoy equipment {item}"
            );
        }
        ensure!(
            data.item_definition(FILE)
                .is_some_and(|f| f.flags.contains("NO_DROP") && f.volume_ml >= 1)
                && self
                    .rewards
                    .iter()
                    .any(|g| g.item == "RobofacCoin" && g.count == 2),
            "invalid convoy data or payment"
        );
        self.prepare_camp(data, maps, seed)?;
        self.site.report = Some(end);
        let convoy = maps
            .mission_chunk("robofac_mi2_convoy_ambush_chunk")?
            .clone();
        let wrecks: Vec<Wreck> = serde_json::from_value(convoy["place_vehicles"].clone())?;
        ensure!(
            wrecks.len() == 3
                && wrecks
                    .iter()
                    .all(|w| w.fuel == 0 && w.status == 1 && w.chance == 100),
            "invalid convoy vehicles"
        );
        self.site.factory = Some(FactoryPlan { convoy, wrecks });
        Ok(())
    }
}

use super::{Download, Encounter, NpcReport, QuestStatus, State, World};
use crate::{world::items::UseDenial, Point, MOVES_PER_TURN};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Wreck {
    pub vehicle: String,
    x: u16,
    y: u16,
    fuel: u8,
    status: u8,
    chance: u8,
}
impl Wreck {
    pub fn origin(&self) -> Point {
        Point {
            x: self.x,
            y: self.y,
        }
    }
}
impl MissionDefinition {
    pub(in crate::world) fn convoy_wrecks(&self) -> Option<&[Wreck]> {
        self.site.factory.as_ref().map(|f| f.wrecks.as_slice())
    }
}
impl World<'_> {
    /// Keep mapgen monsters out of the disabled vehicles before the
    /// encounter is copied into a live campaign. The original spawn slot
    /// and all its loot are unchanged.
    pub(crate) fn reserve_convoy(&mut self, task: &MissionDefinition) -> Result<()> {
        use std::collections::BTreeSet;
        let vehicles = self.map.catalog().vehicle_catalog()?;
        let mut taken = BTreeSet::new();
        for wreck in task.convoy_wrecks().context("missing convoy vehicles")? {
            let design = vehicles
                .prototypes()
                .get(&wreck.vehicle)
                .context("missing convoy prototype")?;
            let mut mounts = BTreeSet::new();
            for m in &design.parts {
                let p = Point {
                    x: wreck
                        .x
                        .checked_add_signed(m.offset[0])
                        .context("invalid vehicle x")?,
                    y: wreck
                        .y
                        .checked_add_signed(m.offset[1])
                        .context("invalid vehicle y")?,
                };
                ensure!(
                    self.map.standing_cost(p).is_some() && !taken.contains(&p),
                    "blocked convoy mount"
                );
                mounts.insert(p);
            }
            taken.extend(mounts);
        }
        let body = self.field_target().context("missing convoy target")?.1;
        ensure!(!taken.contains(&body), "vehicle covers the convoy casualty");
        taken.insert(body);
        let mut occupied: BTreeSet<_> = self.zombies.iter().map(|m| m.position).collect();
        for m in &mut self.zombies {
            let origin = m.position;
            if !taken.contains(&origin) {
                continue;
            }
            let at = (1..self.map.height() - 1)
                .flat_map(|y| (1..self.map.width() - 1).map(move |x| Point { x, y }))
                .filter(|p| {
                    !taken.contains(p)
                        && !occupied.contains(p)
                        && *p != self.player
                        && self.map.standing_cost(*p).is_some()
                        && self
                            .map
                            .at(*p)
                            .is_some_and(|c| m.definition.map_or(true, |d| d.allows_water_depth(c)))
                })
                .min_by_key(|p| (super::distance(origin, *p), p.y, p.x))
                .context("no free convoy monster square")?;
            occupied.remove(&origin);
            occupied.insert(at);
            m.position = at;
        }
        Ok(())
    }
}

/// BN `iuse::mind_splicer`, the use of the kit.
pub(in crate::world) const SPLICER: &str = "MIND_SPLICER";
const BODY: &str = "rmi2_corpse";
const MINUTE: u32 = 60 * MOVES_PER_TURN;
const SEGMENT: u32 = 10 * MINUTE;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Convoy {
    giver: u32,
    issued_at: u64,
    kit: u64,
    issued_card: u64,
    scene: Option<Scene>,
    recording: Option<Recording>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Scene {
    zone: String,
    body: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Recording {
    card: u64,
    firstaid: u8,
    dexterity: u8,
    intervals: Vec<Interval>,
    download: Option<Download>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Interval {
    at: u64,
    moves: u32,
}

impl Recording {
    fn duration(&self) -> u32 {
        // BN iuse::mind_splicer sets the total once, when work begins.
        let minutes =
            150 - 20 * (i32::from(self.firstaid) - 1) - 10 * (i32::from(self.dexterity) - 8);
        minutes.max(30) as u32 * MINUTE
    }
    fn worked(&self) -> u32 {
        self.intervals
            .iter()
            .fold(0, |moves, i| moves.saturating_add(i.moves))
    }
    fn new(world: &World<'_>, card: u64) -> Self {
        Self {
            card,
            firstaid: world.skill("firstaid"),
            dexterity: world.spell_survivor().map_or(8, |s| s.dexterity),
            intervals: Vec::new(),
            download: None,
        }
    }
}

/// The client lists the real cards on hand. A finished recording stays
/// attached to the same physical card while it is dropped or in storage.
#[derive(Debug, Serialize)]
pub struct ConvoyStatus<'a> {
    pub kit: u64,
    pub issued_card: u64,
    pub cards: Vec<u64>,
    pub kit_carried: bool,
    pub corpse: Option<Point>,
    pub on_site: bool,
    pub active: bool,
    pub card: Option<u64>,
    pub moves: u32,
    pub remaining: u32,
    pub download: Option<&'a Download>,
    pub ready: bool,
    pub reported: bool,
}

impl World<'_> {
    pub(super) fn issue_convoy(&mut self, report: &NpcReport) -> Result<()> {
        let get = |kind| -> Result<u64> {
            report
                .received
                .iter()
                .find(|&&id| {
                    self.instance(id)
                        .is_some_and(|it| self.item_id(it.kind) == kind)
                })
                .copied()
                .context("missing issued convoy item")
        };
        let state = Convoy {
            giver: report.id,
            issued_at: self.elapsed_moves,
            kit: get(KIT)?,
            issued_card: get(CARD)?,
            scene: None,
            recording: None,
        };
        let slot = &mut self.community.as_mut().expect("community").state.convoy;
        ensure!(slot.is_none(), "convoy equipment already issued");
        *slot = Some(state);
        Ok(())
    }

    pub(super) fn register_convoy(&mut self) -> Result<()> {
        let Some((JOB, at, _)) = self.field_target() else {
            return Ok(());
        };
        let body = self
            .instances()
            .find(|it| it.position == Some(at) && self.item_id(it.kind) == BODY)
            .context("missing convoy casualty")?
            .id;
        let scene = Scene {
            zone: self.active_zone().into(),
            body,
        };
        let log = self
            .community
            .as_mut()
            .expect("community")
            .state
            .convoy
            .as_mut()
            .context("convoy not accepted")?;
        ensure!(log.scene.is_none(), "convoy already visited");
        log.scene = Some(scene);
        Ok(())
    }

    fn convoy_log(&self) -> Option<&Convoy> {
        self.community.as_ref()?.state.convoy.as_ref()
    }

    pub(super) fn mission_item_kind(&self, id: u64) -> Option<&str> {
        self.kind_anywhere(id).map(|t| self.item_id(t))
    }

    pub fn convoy_status(&self) -> Option<ConvoyStatus<'_>> {
        let log = self.convoy_log()?;
        let giver = self.npc(log.giver)?;
        let active = giver
            .quests()
            .any(|q| q.id == JOB && q.status == QuestStatus::Active);
        let scene = log.scene.as_ref().filter(|s| s.zone == self.active_zone());
        let corpse = scene
            .and_then(|s| self.instance(s.body))
            .and_then(|it| it.position);
        let kit_carried = self.trader_item(log.kit) == Some(KIT);
        // A misplaced recording stays with the item, even in a parked
        // vehicle or another zone. Only destruction permits a new copy.
        let scan = log.recording.as_ref().filter(|s| {
            giver.completed.contains(JOB) || self.mission_item_kind(s.card) == Some(CARD)
        });
        let moves = scan.map_or_else(|| Recording::new(self, 0).duration(), Recording::duration);
        let download = scan.and_then(|s| s.download.as_ref());
        let mut cards = self
            .instances()
            .filter(|it| self.item_id(it.kind) == CARD && self.trader_item(it.id) == Some(CARD))
            .map(|it| it.id)
            .collect::<Vec<_>>();
        // Re-opening the prompt continues the same card by default.
        if let Some(record) = scan {
            if let Some(i) = cards.iter().position(|id| *id == record.card) {
                cards.rotate_left(i);
            }
        }
        let ready = active && kit_carried && download.is_some_and(|d| cards.contains(&d.drive));
        Some(ConvoyStatus {
            kit: log.kit,
            issued_card: log.issued_card,
            cards,
            kit_carried,
            corpse,
            on_site: scene.is_some(),
            active,
            card: scan.map(|r| r.card),
            moves,
            remaining: moves.saturating_sub(scan.map_or(0, Recording::worked)),
            download,
            ready,
            reported: giver.completed.contains(JOB),
        })
    }

    /// Put the survivor on the casualty of this site and end the monsters
    /// there, so that a client test needs no fight on the way.
    #[cfg(feature = "test-fixtures")]
    #[doc(hidden)]
    pub fn stand_on_test_casualty(&mut self) -> Result<Point> {
        let corpse = self.convoy_status().and_then(|s| s.corpse);
        while !self.zombies.is_empty() {
            ensure!(self.kill_monster(0), "fixture monster stays");
        }
        self.player = corpse.context("missing fixture casualty")?;
        self.invalidate_visibility();
        self.refresh_senses();
        Ok(self.player)
    }

    /// Whether the kit has nothing to do on this square.
    pub(in crate::world) fn splicer_denial(&self, kit: u64) -> Option<UseDenial> {
        if self.is_riding() {
            return Some(UseDenial::Mounted);
        }
        let ready = self.convoy_status().is_some_and(|s| {
            s.active
                && s.on_site
                && s.kit == kit
                && s.corpse == Some(self.player)
                && s.download.is_none()
        });
        (!ready).then_some(UseDenial::NothingHere)
    }

    /// Use the kit on the casualty until the copy is on `card`, as BN's
    /// activity does. False means that something interrupted the work; the
    /// same card goes on from there.
    pub fn splice_mind(&mut self, kit: u64, card: u64) -> Result<bool> {
        ensure!(self.hp > 0, "only the living use items");
        if let Some(denial) = self.splicer_denial(kit) {
            anyhow::bail!("the item cannot be used now: {denial:?}");
        }
        let mut next = self.clone();
        let done = loop {
            let status = next.convoy_status().context("no convoy assignment")?;
            if status.download.is_some() {
                break true;
            }
            let index = status.cards.iter().position(|&id| id == card);
            if !next.run_convoy(index.context("carry a data card")?)? {
                break next.convoy_status().is_some_and(|s| s.download.is_some());
            }
        };
        *self = next;
        Ok(done)
    }

    /// Spend at most ten minutes per confirmation. An attack, symptom or
    /// interruption records just the time actually spent on the scan. True
    /// means that nothing cut the time short.
    pub(super) fn run_convoy(&mut self, index: usize) -> Result<bool> {
        let status = self.convoy_status().context("no convoy assignment")?;
        ensure!(
            status.active && status.on_site && status.corpse == Some(self.player),
            "stand on the convoy casualty"
        );
        ensure!(!self.is_riding(), "dismount before using the kit");
        ensure!(status.kit_carried, "carry the issued kit");
        let card = *status.cards.get(index).context("carry a data card")?;
        ensure!(status.download.is_none(), "the card is already recorded");
        let mut scan = self
            .convoy_log()
            .and_then(|s| s.recording.as_ref())
            .filter(|s| s.card == card)
            .cloned()
            .unwrap_or_else(|| Recording::new(self, card));
        let at = self.elapsed_moves;
        let budget = SEGMENT.min(scan.duration() - scan.worked());
        self.advance_activity(budget)?;
        let moves = u32::try_from(self.elapsed_moves - at)?.min(budget);
        ensure!(moves > 0, "recording did not advance");
        scan.intervals.push(Interval { at, moves });
        if scan.worked() == scan.duration() && self.hp > 0 && self.trader_item(card) == Some(CARD) {
            // Files with NO_DROP never become independent inventory rows.
            scan.download = Some(Download {
                drive: card,
                file: FILE.into(),
            });
        }
        self.community
            .as_mut()
            .expect("community")
            .state
            .convoy
            .as_mut()
            .expect("issued")
            .recording = Some(scan);
        Ok(moves == budget && self.hp > 0)
    }

    pub(super) fn turn_in_convoy(&mut self, giver: u32) -> Result<()> {
        let log = self.convoy_log().context("missing issued equipment")?;
        ensure!(
            giver == log.giver && self.convoy_status().is_some_and(|s| s.ready),
            "return the kit and recorded card"
        );
        let (kit, card) = (log.kit, log.recording.as_ref().expect("ready").card);
        self.remove_sale(kit)?;
        self.remove_sale(card)
    }

    pub(super) fn validate_convoy(&self, state: &State) -> Result<()> {
        let enabled =
            self.mission_definition(JOB).and_then(|q| q.encounter()) == Some(Encounter::Convoy);
        let issued = state.npcs.iter().find(|n| {
            n.completed.contains(JOB) || n.quests().any(|q| q.id == JOB && q.accepted_at.is_some())
        });
        let Some(log) = state.convoy.as_ref() else {
            ensure!(!enabled || issued.is_none(), "missing convoy issue");
            return Ok(());
        };
        let giver = issued.context("unearned convoy equipment")?;
        let reported = giver.completed.contains(JOB);
        ensure!(
            enabled
                && giver.id == log.giver
                && log.issued_at < self.elapsed_moves
                && (reported
                    || giver
                        .quests()
                        .any(|q| q.id == JOB && q.accepted_at == Some(log.issued_at))),
            "invalid convoy offer"
        );
        let kind = |id| self.mission_item_kind(id);
        let valid =
            |id, name| id > 0 && id <= self.items.last_id && kind(id).map_or(true, |k| k == name);
        ensure!(
            log.kit.checked_add(1) == Some(log.issued_card)
                && valid(log.kit, KIT)
                && valid(log.issued_card, CARD),
            "invalid convoy equipment"
        );
        let zone = state.populated.iter().find(|zone| {
            self.zone_map(zone)
                .and_then(|m| m.assignment.as_deref())
                .is_some_and(|a| a.id == JOB)
        });
        let Some(scene) = &log.scene else {
            ensure!(
                zone.is_none() && log.recording.is_none() && !reported,
                "missing convoy site"
            );
            return Ok(());
        };
        ensure!(
            Some(&scene.zone) == zone
                && scene.body > log.kit.max(log.issued_card)
                && valid(scene.body, BODY),
            "invalid convoy casualty"
        );
        let Some(scan) = &log.recording else {
            ensure!(!reported, "missing memory recording");
            return Ok(());
        };
        ensure!(
            self.stat_range().contains(&scan.dexterity)
                && scan.firstaid <= 10
                && valid(scan.card, CARD)
                && ![scene.body, log.kit].contains(&scan.card)
                && !scan.intervals.is_empty(),
            "invalid recording equipment"
        );
        let mut earliest = log.issued_at.max(self.civilian_arrival(&scene.zone));
        let mut worked = 0;
        for slot in &scan.intervals {
            ensure!(
                slot.at >= earliest
                    && (1..=SEGMENT).contains(&slot.moves)
                    && slot.moves <= scan.duration() - worked,
                "invalid recording interval"
            );
            earliest = slot
                .at
                .checked_add(u64::from(slot.moves))
                .context("invalid recording time")?;
            worked += slot.moves;
        }
        ensure!(
            earliest <= self.elapsed_moves
                && match &scan.download {
                    Some(file) =>
                        file.drive == scan.card && file.file == FILE && worked == scan.duration(),
                    None =>
                        !reported
                            && (worked < scan.duration()
                                || self.hp == 0
                                || kind(scan.card).is_none()),
                }
                && (!reported || (kind(log.kit).is_none() && kind(scan.card).is_none())),
            "invalid convoy recording"
        );
        Ok(())
    }
}
