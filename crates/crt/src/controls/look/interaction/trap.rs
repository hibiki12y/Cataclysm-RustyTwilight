//! A trap just across a map edge keeps its actual location through a
//! confirmation, a web click, a checkpoint and replay.
use super::{
    community, examine, targets, Deed, Direction, Key, Language, ListPanel, Page, PanelMenu,
    PanelRow, Session, Step, EXAMINE,
};
use crate::controls::panels::After;
use anyhow::{ensure, Context, Result};
use crt_core::Trap;

pub(super) fn question(trap: &Trap, language: Language) -> String {
    let name = language.trap_name(trap);
    let question = if trap.difficulty == 0 && trap.avoidance == 0 {
        language.text("회수하시겠습니까?", "Take down?")
    } else {
        language.text("해체하시겠습니까?", "Disarm?")
    };
    format!(
        "{} {question}",
        language.text(
            &format!("{name}이(가) 있습니다."),
            &format!("There is a {name} there.")
        )
    )
}

// The signed square occupies 36 bits. The sorted trap catalog is bound by
// the save's trap rules hash. Both answers fit an exact JSON integer.
const SQUARE: u64 = (1 << 36) - 1;
const TRAP: u64 = 1 << 52;

pub(super) fn target_key<'a>(
    game: &Session<'a>,
    at: [i16; 2],
    dir: Direction,
) -> Option<(u64, &'a Trap)> {
    if !examine::ready_for_site(game) {
        return None;
    }
    let world = &game.mission.world;
    let trap = world.neighbor_disarm_target(dir)?;
    let slot = world
        .map()
        .catalog()
        .traps()
        .position(|t| t.id == trap.id)?;
    let slot = u16::try_from(slot).ok()?;
    Some((
        TRAP | (u64::from(slot) << 36) | Key::EdgeSquare(at).id(),
        trap,
    ))
}

fn target<'a>(game: &Session<'a>, key: u64) -> Option<(Direction, &'a Trap)> {
    let Key::EdgeSquare(at) = Key::read(key & SQUARE)? else {
        return None;
    };
    let dir = targets::edge_direction(game.mission.world.player(), at)?;
    let (current, trap) = target_key(game, at, dir)?;
    (current == key).then_some((dir, trap))
}

pub(super) fn examined<'a>(game: &Session<'a>, menu: &PanelMenu) -> Option<(u64, &'a Trap)> {
    let [Page { key, row: 0 }] = menu.pages.as_slice() else {
        return None;
    };
    if menu.id != EXAMINE.id || key & TRAP == 0 {
        return None;
    }
    target(game, *key).map(|(_, trap)| (*key, trap))
}

pub(super) fn prompt(key: u64, trap: &Trap, language: Language) -> ListPanel {
    let mut list = ListPanel::new(EXAMINE.id, question(trap, language));
    // Each accelerator addresses the same row as a click. A whole-list
    // action would discard the location supplied by the client.
    for (id, shortcut, label) in [
        (key, 'y', language.text("예", "Yes")),
        (key - 1, 'n', language.text("아니오", "No")),
    ] {
        list.rows.push(PanelRow {
            shortcut: Some(shortcut),
            ..PanelRow::new(id, [label])
        });
    }
    list.query_yn(key - 1, language);
    list.action('.', language.text("선택", "Select"));
    list
}

pub(super) fn apply(game: &mut Session, selected: u64, deed: &Deed) -> Result<Step> {
    if *deed == Deed::Act('l') {
        return super::stations::ride(game, selected);
    }
    if *deed != Deed::Act('d') {
        return community::examine::apply(game, selected, deed);
    }
    ensure!(game.mission.scenario_world(), "not in a scenario");
    let (dir, _) = target(game, selected).context("trap no longer in reach")?;
    game.mission.world.disarm_neighbor_trap(dir)?;
    Ok(Step::Then(After::Map))
}
