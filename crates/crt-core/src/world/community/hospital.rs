//! The doctor's task binds the evidence to specific inventory instances.
//! The ordinary liquid inventory and USB hand-in rules remain authoritative.
use super::{distance, Download, Encounter, QuestStatus, State, World};
use crate::Point;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

pub(super) const JOB: &str = "MISSION_GET_ZOMBIE_BLOOD_ANAL";
const KIT: &str = "vacutainer";
const SAMPLE: &str = "blood_tainted";
pub(in crate::world) const DATA: &str = "software_blood_data";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HospitalProgress {
    origin: String,
    monster: String,
    slot: usize,
    died_at: u64,
    obtained_at: u64,
    pub kit: u64,
    pub sample: u64,
    pub download: Option<Download>,
    hospital: Option<String>,
    recorded_at: Option<u64>,
}

impl HospitalProgress {
    /// The data of this drive is gone with it.
    pub(super) fn forget_download(&mut self, drive: u64) {
        if self.download.as_ref().is_some_and(|d| d.drive == drive) {
            self.download = None;
            self.hospital = None;
            self.recorded_at = None;
        }
    }
}

impl World<'_> {
    pub fn hospital_progress(&self) -> Option<&HospitalProgress> {
        self.community.as_ref()?.state.hospital.as_ref()
    }

    pub fn hospital_console(&self) -> Option<(Point, Point)> {
        let s = self.map.assignment.as_ref()?;
        if s.id != JOB {
            return None;
        }
        Some((s.at, s.scanner?))
    }

    fn hospital_job(&self) -> bool {
        self.mission_definition(JOB).and_then(|d| d.encounter()) == Some(Encounter::Hospital)
            && self.npcs().any(|n| {
                n.quests()
                    .any(|q| q.id == JOB && q.status == QuestStatus::Active)
            })
    }

    fn zombie(&self, monster: &str) -> bool {
        self.map
            .catalog()
            .monster_definition(monster)
            .is_some_and(|d| d.species.contains("ZOMBIE"))
    }

    fn valid_sample(&self, p: &HospitalProgress) -> bool {
        self.contents(p.kit)
            .is_some_and(|s| s.id == p.sample && s.charges == 1 && self.item_id(s.kind) == SAMPLE)
    }

    pub fn can_collect_sample(&self) -> bool {
        self.hospital_job()
            && !self
                .hospital_progress()
                .is_some_and(|p| p.download.is_some() || self.valid_sample(p))
            && self
                .corpses()
                .any(|c| c.position == self.player && self.zombie(&c.monster))
    }

    pub(super) fn hospital_action(&mut self) -> Result<()> {
        ensure!(self.hospital_job(), "no active hospital assignment");
        if self.can_collect_sample() {
            let body = self
                .corpses()
                .find(|c| c.position == self.player && self.zombie(&c.monster))
                .cloned()
                .context("missing zombie corpse")?;
            let kit = self
                .instances()
                .find(|i| self.trader_item(i.id) == Some(KIT))
                .context("no empty kit in inventory")?
                .id;
            let liquid = self
                .map
                .catalog()
                .item_kind(SAMPLE)
                .context("missing sample item")?;
            let sample = self.fill_empty_vessel(kit, liquid, 1)?;
            let p = HospitalProgress {
                origin: self.active_zone().into(),
                monster: body.monster,
                slot: body.slot,
                died_at: body.died_at,
                obtained_at: self.elapsed_moves,
                kit,
                sample,
                download: None,
                hospital: None,
                recorded_at: None,
            };
            self.community.as_mut().expect("enabled").state.hospital = Some(p);
            return Ok(());
        }
        let (console, machine) = self.hospital_console().context("not the hospital lab")?;
        let p = self.hospital_progress().context("missing mission sample")?;
        ensure!(
            distance(self.player, console) == 1
                && self.distance_to(self.player, machine) <= 2
                && self
                    .map
                    .at(console)
                    .is_some_and(|c| c.terrain.id == "t_console")
                && self
                    .map
                    .at(machine)
                    .and_then(|c| c.furniture)
                    .is_some_and(|f| f.id == "f_centrifuge"),
            "stand beside the hospital terminal"
        );
        ensure!(
            p.download.is_none()
                && self.valid_sample(p)
                && self
                    .instance(p.kit)
                    .is_some_and(|it| it.position == Some(machine) && self.item_id(it.kind) == KIT)
                && matches!(self.items_at(machine), [(_, 1)]),
            "missing or ambiguous mission item"
        );
        let drive = self
            .instances()
            .find(|it| self.trader_item(it.id) == Some("usb_drive"))
            .context("carry an empty USB drive")?
            .id;
        let zone = self.active_zone().to_owned();
        let p = self
            .community
            .as_mut()
            .expect("enabled")
            .state
            .hospital
            .as_mut()
            .expect("checked");
        p.download = Some(Download {
            drive,
            file: DATA.into(),
        });
        p.hospital = Some(zone);
        p.recorded_at = Some(self.elapsed_moves);
        Ok(())
    }

    /// The body that the sample came from has a new number on another map.
    pub(in crate::world) fn follow_sampled_body(
        &mut self,
        (from, prior): (&str, usize),
        (to, slot): (&str, usize),
    ) {
        let Some(c) = &mut self.community else {
            return;
        };
        let sampled = c.state.hospital.as_mut();
        if let Some(p) = sampled.filter(|p| p.origin == from && p.slot == prior) {
            (p.origin, p.slot) = (to.to_owned(), slot);
        }
    }

    pub(super) fn hospital_drive(&self) -> Option<u64> {
        let d = self.hospital_progress()?.download.as_ref()?;
        (d.file == DATA && self.trader_item(d.drive) == Some("usb_drive")).then_some(d.drive)
    }

    pub(super) fn hand_in_hospital(&mut self) -> Result<()> {
        self.remove_sale(self.hospital_drive().context("missing recorded drive")?)
    }

    pub(super) fn validate_hospital(&self, state: &State) -> Result<()> {
        let selected =
            self.mission_definition(JOB).and_then(|d| d.encounter()) == Some(Encounter::Hospital);
        let done = state.npcs.iter().any(|n| n.completed.contains(JOB));
        let Some(p) = &state.hospital else {
            ensure!(!selected || !done, "missing hospital progress");
            return Ok(());
        };
        ensure!(
            selected
                && (done
                    || state
                        .npcs
                        .iter()
                        .flat_map(|n| n.quests())
                        .any(|q| q.id == JOB && q.accepted_at.is_some_and(|t| t <= p.obtained_at)))
                && self.zombie(&p.monster)
                && self.corpse_history(&p.origin, p.slot, (p.died_at, p.obtained_at), &p.monster)
                && p.died_at <= p.obtained_at
                && p.obtained_at < self.elapsed_moves
                && state.populated.contains(&p.origin)
                && p.kit > 0
                && p.kit < p.sample
                && p.sample <= self.items.last_id
                && self
                    .instance(p.kit)
                    .map_or(true, |it| self.item_id(it.kind) == KIT)
                && self.instance(p.sample).is_none(),
            "invalid hospital evidence"
        );
        match (&p.download, &p.hospital, p.recorded_at) {
            (None, None, None) if !done => Ok(()),
            (Some(d), Some(zone), Some(at)) => {
                ensure!(
                    at > p.obtained_at
                        && at < self.elapsed_moves
                        && at >= self.civilian_arrival(zone)
                        && self
                            .zone_map(zone)
                            .and_then(|m| m.assignment.as_ref())
                            .is_some_and(|s| s.id == JOB && s.scanner.is_some())
                        && d.file == DATA
                        && d.drive > 0
                        && d.drive <= self.items.last_id
                        && d.drive != p.kit
                        && d.drive != p.sample
                        && self
                            .instance(d.drive)
                            .map_or(true, |it| !done && self.item_id(it.kind) == "usb_drive"),
                    "invalid hospital download"
                );
                Ok(())
            }
            _ => anyhow::bail!("incomplete hospital evidence"),
        }
    }
}
