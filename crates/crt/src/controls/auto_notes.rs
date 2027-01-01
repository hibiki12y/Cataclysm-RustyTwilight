//! BN's manager of automatic notes: which kinds of map extras get a note.

use anyhow::{bail, Context, Result};
use crt_core::gates;

use super::{
    panels::{Deed, PanelDef, Step, SELECT},
    PanelMenu, Session,
};
use crate::{
    map_notes::auto::discovered,
    view::{
        panels::{ListPanel, PanelRow},
        Language,
    },
};

/// `auto_note_manager_gui`.
pub(crate) const PANEL: PanelDef = PanelDef {
    id: "auto_notes",
    key: None,
    label: ("자동 메모 관리자", "Auto notes manager"),
    available: |game| {
        let mission = &game.mission;
        mission.scenario_world()
            && mission.world.in_wave(gates::UI_WORLD_OPTIONS)
            && !mission.phase.finished()
    },
    open: |_| Step::Free,
    content,
    choose,
};

const SWITCH: char = 't';
const ENABLE: char = 'e';
const DISABLE: char = 'd';

fn content(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let notes = &game.scenario_controls.auto_notes;
    let on = !notes.off && !notes.no_extras;
    let title = format!(
        "{} · {} {}",
        tr(PANEL.label.0, PANEL.label.1),
        tr("자동 메모 설정:", "Auto notes enabled:"),
        if on {
            tr("켬", "True")
        } else {
            tr("끔", "False")
        }
    );
    let mut list = ListPanel::new(PANEL.id, title);
    list.switched = Some(on);
    let data = game.mission.world.map().catalog();
    if let Some((id, _)) = discovered(&game.mission) {
        if let Some(label) = data.extra_label(id) {
            let enabled = notes.notes_extra(&game.mission, id);
            let state = if enabled {
                tr("예", "yes")
            } else {
                tr("아니오", "no")
            };
            let name = language.map_extra(&label.name);
            let sign = label.symbol.map_or_else(String::new, String::from);
            let mut row = PanelRow::new(1, [name, sign, state.to_owned()]);
            // A disabled note is still a selectable row in the manager.
            row.tone = (!enabled).then_some(crate::view::marks::Tone::Muted);
            row.detail = language.map_extra(&label.description);
            list.rows.push(row);
        }
    }
    list.empty = Some(
        tr(
            "이 목록을 채우기 위하여 더 특별한 만남을 발견하십시오.",
            "Discover more special encounters to populate this list",
        )
        .into(),
    );
    list.action('.', tr("전환", "Toggle"));
    list.action(ENABLE, tr("활성화", "Enable"));
    list.action(DISABLE, tr("비활성화", "Disable"));
    list.whole_action(SWITCH, tr("자동 메모 켜기/끄기", "Switch auto notes"));
    list
}

fn choose(game: &mut Session, _: u64, deed: &Deed) -> Result<Step> {
    if *deed == Deed::Act(SWITCH) {
        // BN turns the option for map extras on together with the main one.
        let notes = &mut game.scenario_controls.auto_notes;
        let on = !notes.off && !notes.no_extras;
        notes.off = on;
        notes.no_extras &= on;
        return Ok(Step::Changed);
    }
    let (id, _) = discovered(&game.mission).context("no map extra is known")?;
    let id = id.to_owned();
    let now = game
        .scenario_controls
        .auto_notes
        .notes_extra(&game.mission, &id);
    let wanted = match deed {
        Deed::Act('.' | SELECT) => !now,
        Deed::Act(ENABLE) => true,
        Deed::Act(DISABLE) => false,
        _ => bail!("no such action"),
    };
    if wanted == now {
        return Ok(Step::Free);
    }
    let switched = &mut game.scenario_controls.auto_notes.switched;
    if !switched.remove(&id) {
        switched.insert(id);
    }
    Ok(Step::Changed)
}
