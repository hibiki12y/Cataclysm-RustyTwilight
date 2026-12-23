//! The list of the bodies that the water extraction implant can drain, and
//! the words of what the survival implants do. The rules are in
//! `world::bionics::survival` of the core.
use anyhow::{bail, Context, Result};
use crt_core::{SignKind, World};

use super::{
    panels::{Deed, PanelDef, Step},
    PanelMenu, Session,
};
use crate::{
    messages::Message,
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

const ID: &str = "bio_water_extractor";

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "water-extract",
    key: None,
    label: ("시체에서 물 추출", "Extract water from a body"),
    available: |game| {
        let world = &game.mission.world;
        let extractor = world.map().catalog().bionic(ID);
        !game.mission.phase.finished()
            && extractor.is_some_and(|b| world.bionic_runs(b))
            && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
    },
    open: |_| Step::Free,
    content: list,
    choose,
};

/// Bodies on the survivor's square that still hold water.
fn bodies<'a>(world: &'a World) -> impl Iterator<Item = (usize, &'a str, u16)> {
    world
        .corpses()
        .filter(|body| body.position == world.player())
        .map(|body| (body.slot, body.monster.as_str(), world.water_in(body)))
        .filter(|&(.., water)| water > 0)
}

fn list(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let mut list = ListPanel::new("water-extract", tr("물 추출", "Water extraction"));
    list.rows = bodies(world)
        .map(|(slot, monster, water)| {
            let cells = [
                monster.to_owned(),
                format!("{} {water}", tr("깨끗한 물", "Clean water")),
                "20 kJ".to_owned(),
            ];
            let mut row = PanelRow::new(slot as u64 + 1, cells);
            row.detail = tr(
                "빈 용기에 담습니다. 남는 물은 시체에 기록됩니다.",
                "Fills carried containers. The rest stays in the body.",
            )
            .into();
            row
        })
        .collect();
    if list.rows.is_empty() {
        list.title = tr(
            "이 칸에 물을 뽑을 시체가 없습니다.",
            "There is no suitable corpse on this tile.",
        )
        .into();
    } else {
        list.action('.', tr("추출", "Extract"));
    }
    list
}

/// Why nothing can be drawn, in both languages.
fn refusal(world: &World) -> Option<(&'static str, &'static str)> {
    let cost = world.map().catalog().bionic(ID)?.activation_j;
    if world.bionic_power_j() < u64::from(cost) {
        Some(("전력이 부족합니다.", "Not enough power."))
    } else if world.water_vessels().is_empty() {
        Some(("빈 용기가 없습니다.", "No container has room."))
    } else {
        None
    }
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    if *deed != Deed::Act('.') {
        bail!("no such action");
    }
    let world = &mut game.mission.world;
    let slot = row.checked_sub(1).context("no body on this square")?;
    let slot = usize::try_from(slot)?;
    if let Some((ko, en)) = refusal(world) {
        game.tell(Message::new(Tone::Warn, ko, en));
        return Ok(Step::Free);
    }
    let power = world.bionic_power_j();
    let water = world.extract_water(slot)?;
    let spent = (power - world.bionic_power_j()) / 1000;
    game.tell(Message::new(
        Tone::Good,
        &format!("깨끗한 물 +{water}, -{spent} kJ"),
        &format!("Clean water +{water}, -{spent} kJ"),
    ));
    Ok(Step::Changed)
}

/// What a device did on its own.
pub(crate) fn sign_words(kind: SignKind, language: Language) -> &'static str {
    let tr = |ko, en| language.text(ko, en);
    match kind {
        SignKind::Scrubbed => tr("방사능 정화 주기 완료", "Scrubbing cycle complete"),
        SignKind::Pixelated => tr("시야가 깨져 보입니다", "Your vision pixelates"),
        SignKind::Spasm => tr("경련으로 쓰러졌습니다", "You spasm and fall"),
        SignKind::Shaking => tr("합선으로 몸이 떨립니다", "A short circuit makes you shake"),
        SignKind::Itching => tr("고장 난 장치가 가렵습니다", "A faulty implant itches"),
        SignKind::Scratching => tr("가려운 곳을 긁습니다", "You scratch yourself"),
        SignKind::Discharged => tr("장치가 방전되며 아픕니다", "An implant discharges and hurts"),
        SignKind::Glowing => tr("피부 밑에서 빛이 납니다", "Something glows under your skin"),
        SignKind::PoweredDown => tr("장치의 전력이 끊겼습니다", "An implant powers down"),
    }
}

/// The sign of an implant that came during the last action.
pub(crate) fn news(session: &Session, language: Language) -> Option<&'static str> {
    let sign = session.mission.world.implant_sign()?;
    let second = sign.second * u64::from(crt_core::MOVES_PER_TURN);
    (second > session.action_start()).then(|| sign_words(sign.kind, language))
}
