//! The list of what moves a vehicle besides the wheel: taking hold of it on
//! foot, and auto-drive from the driver's seat.

use anyhow::{bail, Context, Result};
use crt_core::vehicles::Vehicle;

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
            && VehicleMenu::nearby(&game.world)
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
    for v in VehicleMenu::nearby(&game.world) {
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
    let (vehicle, part) = VehicleMenu::nearby(&game.world)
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
    let after = [Language::Ko, Language::En].map(|lang| {
        let v = game.world.vehicle(vehicle)?;
        let row = rows(game, v, lang)
            .into_iter()
            .find(|row| row.part == part)?;
        Some(format!("{}: {}", row.name, row.state))
    });
    if let [Some(ko), Some(en)] = after {
        session.tell(Message::new(Tone::Good, &ko, &en));
    }
    Ok(Step::Changed)
}
