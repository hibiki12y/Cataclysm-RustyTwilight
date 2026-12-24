//! The translocator list as data: the gates within reach, the destinations
//! and, for a known translocation spell, the casts.
use crt_core::Translocator;

use super::{
    fit_name,
    panels::{ListPanel, PanelRow},
    Language,
};
use crate::controls::{
    translocator::{at_gate, beside, CAST, DEACTIVATE, ID, NOWHERE, TRAVEL},
    PanelMenu, Session,
};

/// The columns of a name in a row of the narrowest screen.
const NAME: usize = 24;

fn name(language: Language, gate: &Translocator) -> String {
    if gate.name.is_empty() {
        language.text("이름 없는 장치", "unnamed gate").to_owned()
    } else {
        fit_name(&gate.name, NAME)
    }
}

pub(crate) fn list(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let zone = world.active_zone();
    let gates = world.translocators();
    let mut list = ListPanel::new(ID, tr("이동 장치", "Translocator"));
    let within = beside(world);
    for &(row, at) in &within {
        let known = gates.iter().find(|g| g.zone == zone && g.position == at);
        let cell = match known {
            Some(gate) => format!("{}: {}", tr("곁의 장치", "Gate here"), name(language, gate)),
            None => tr("곁의 장치: 등록하지 않음", "Gate here: not registered").to_owned(),
        };
        list.rows.push(PanelRow::new(row, [cell]));
    }
    if at_gate(world) {
        for (id, gate) in (TRAVEL..).zip(gates) {
            let cell = format!("{}: {}", tr("이동", "Travel"), name(language, gate));
            list.rows.push(PanelRow::new(id, [cell]));
        }
    }
    let mut casts = 0;
    for (block, spell) in (1..).zip(world.translocation_spells()) {
        casts += 1;
        for (id, gate) in (CAST * block..).zip(gates) {
            let cell = format!("{}: {}", tr("주문", "Cast"), name(language, gate));
            let mut row = PanelRow::new(id, [cell]);
            row.terms.push(spell.id.clone());
            list.rows.push(row);
        }
    }
    if casts > 0 && gates.is_empty() {
        let cell = tr(
            "등록한 이동 장치가 없습니다.",
            "No translocator is registered.",
        );
        let mut row = PanelRow::new(NOWHERE, [cell]);
        row.enabled = false;
        list.rows.push(row);
    }
    let chosen = menu.row.or_else(|| list.rows.first().map(|row| row.id));
    let here = within.iter().find(|&&(row, _)| Some(row) == chosen);
    if here.is_some_and(|&(_, at)| world.knows_translocator(zone, at)) {
        list.action(DEACTIVATE, tr("해제", "Deactivate"));
    } else if here.is_some() {
        list.action('.', tr("등록", "Register"));
    } else {
        list.action('.', tr("이동", "Go"));
    }
    list
}
