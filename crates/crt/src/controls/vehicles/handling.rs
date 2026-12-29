//! The list of what moves a vehicle besides the wheel: taking hold of it on
//! foot, and auto-drive from the driver's seat.

use anyhow::{bail, Context, Result};
use crt_core::{vehicles::Vehicle, World};

use super::{autodrive, grab, VehicleMenu};
use crate::{
    controls::{
        panels::{After, Deed, Step},
        PanelDef, PanelMenu, Session,
    },
    messages::Message,
    mission::Mission,
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "vehicle-handling",
    key: None,
    label: ("차량 몰기", "Move vehicle"),
    available: |session| {
        let game = &session.mission;
        !game.phase.finished()
            && game.campaign.is_some()
            && reachable(&game.world)
                .into_iter()
                .any(|v| !rows(game, v, Language::En).is_empty())
    },
    open: |_| Step::Free,
    content: list,
    choose,
};

/// One row. `part` is the part to grab, or `None` for auto-drive.
pub(super) struct Row {
    pub part: Option<usize>,
    pub name: String,
    pub state: &'static str,
    pub detail: &'static str,
}

/// The vehicles in reach. A held one counts even when it cannot be seen.
fn reachable<'a>(world: &'a World<'_>) -> Vec<&'a Vehicle> {
    let mut found = VehicleMenu::nearby(world);
    let held = world.vehicle_grab().and_then(|g| world.vehicle(g.vehicle));
    found.extend(held.filter(|h| found.iter().all(|v| v.id != h.id)));
    found
}

fn rows(game: &Mission, v: &Vehicle, lang: Language) -> Vec<Row> {
    let mut rows = autodrive::rows(game, v, lang);
    rows.extend(grab::rows(game, v, lang));
    rows
}

fn row_id(vehicle: u32, part: Option<usize>) -> u64 {
    u64::from(vehicle) << 32 | part.map_or(0, |part| part as u64 + 1)
}

fn list(session: &Session, _: &PanelMenu, lang: Language) -> ListPanel {
    let game = &session.mission;
    let mut list = ListPanel::new(PANEL.id, lang.text("차량 몰기", "Move vehicle"));
    for v in reachable(&game.world) {
        for row in rows(game, v, lang) {
            list.rows.push(PanelRow {
                detail: row.detail.to_owned(),
                ..PanelRow::new(
                    row_id(v.id, row.part),
                    [format!("#{}", v.id), row.name, row.state.to_owned()],
                )
            });
        }
    }
    list.action('.', lang.text("고르기", "Choose"));
    list
}

fn choose(session: &mut Session, id: u64, deed: &Deed) -> Result<Step> {
    let game = &mut session.mission;
    let (vehicle, part) = reachable(&game.world)
        .into_iter()
        .find_map(|v| {
            rows(game, v, Language::En)
                .into_iter()
                .find(|row| row_id(v.id, row.part) == id)
                .map(|row| (v.id, row.part))
        })
        .context("no such row in reach")?;
    match (part, deed) {
        (Some(part), Deed::Act('.')) => grab::toggle(game, vehicle, part)?,
        (None, Deed::Act('.')) => {
            return Ok(Step::Square {
                from: game.world.player(),
            })
        }
        (None, &Deed::Square(goal)) => {
            autodrive::drive_to(game, vehicle, goal)?;
            session.tell(autodrive::under_way(goal));
            // The list gives way to the road.
            return Ok(Step::Then(After::Map));
        }
        _ => bail!("no such action"),
    }
    let held = game.world.vehicle_grab().is_some();
    if let Some(v) = game.world.vehicle(vehicle) {
        let [ko, en] = [Language::Ko, Language::En]
            .map(|lang| lang.scenario_vehicle_name(&game.world, v).to_owned());
        let (ko, en) = if held {
            (
                format!("{ko}(을)를 붙잡습니다."),
                format!("You grab the {en}."),
            )
        } else {
            (
                format!("{ko}(을)를 손에서 놓습니다."),
                format!("You release the {en}."),
            )
        };
        session.tell(Message::new(Tone::Good, &ko, &en));
    }
    Ok(Step::Changed)
}

impl Session<'_> {
    /// With something in hand the grab key lets go at once and shows no list,
    /// as `grab` of BN. The record is that of the same row of the list.
    pub(in crate::controls) fn release_grab(&mut self) -> Result<bool> {
        let game = &self.mission;
        let Some(grab) = game.world.vehicle_grab().filter(|_| !game.phase.finished()) else {
            return Ok(false);
        };
        self.open_panel(PANEL.id)?;
        let row = row_id(grab.vehicle, Some(grab.part));
        let released = self.choose(PANEL.id, row, Deed::Act('.'));
        self.cancel();
        released.map(|()| true)
    }
}
