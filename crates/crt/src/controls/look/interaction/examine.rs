//! Resolve a chosen examine square. Menus are free and reconstructed from
//! the live square. A choice goes through the same command as its usual UI.
use anyhow::{bail, ensure, Context, Result};
use crt_core::{work::Offer, Cell, Direction, FieldKind, Point, TransferPlace, World};

use super::{
    adjacent, ledge, liquid, portal, question, stations, work, Deed, Key, Language, ListPanel,
    Page, PanelRow, Session, EXAMINE, JUMP,
};
use crate::{
    controls::{step_key, translocator, HomesteadInput},
    view::{look, names::said_name, panels::Passage},
};

// Work orders have stable ids below this range. Keep these ids exact in JSON.
pub(super) const TAKE: u64 = 1 << 51;
pub(super) const LEAVE: u64 = TAKE + 1;
const DISARM: u64 = TAKE + 2;
const DOUSE: u64 = TAKE + 3;
pub(super) const GATE: u64 = TAKE + 5;
const FENCE: u64 = TAKE + 6;
const FILL: u64 = TAKE + 7;
const SOW: u64 = TAKE + 8;
pub(super) const HARVEST: u64 = TAKE + 9;
const CONTINUE: u64 = TAKE + 10;
const REMOVE: u64 = TAKE + 11;
const NO_PEEK: u64 = TAKE + 12;
const NO_FLAME: u64 = TAKE + 13;
const CONFIRM_SAFE: u64 = TAKE + 14;
const CONFIRM_CLIMB: u64 = TAKE + 15;
const OPEN_DOOR: u64 = TAKE + 16;
const CONFIRM_FIRE_FOLD: u64 = TAKE + 17;
pub(super) const NO_SWIPE: u64 = TAKE + 18;
pub(super) const AGAIN: u64 = TAKE + 19;

pub(super) fn flag(cell: Cell<'_>, name: &str) -> bool {
    cell.terrain.flags.contains(name) || cell.furniture.is_some_and(|f| f.flags.contains(name))
}

/// BN checks CLIMB_SIMPLE first, including on barricades with both flags.
/// The movement command checks the survivor, the obstacle and the landing.
fn climb_key(world: &World, at: Point) -> Option<char> {
    if !world.mobility_enabled()
        || world.boarded_vehicle().is_some()
        || world.is_riding()
        || at == world.player()
        || world.vehicle_wall(world.player(), at)
        || !matches!(world.examine_action(at), Some("chainfence" | "transform"))
    {
        return None;
    }
    let cell = world.map().at(at)?;
    if flag(cell, "CLIMB_SIMPLE") {
        Some('v')
    } else if flag(cell, "CLIMBABLE") {
        Some('g')
    } else {
        None
    }
}

/// A bare fence asks immediately. Furniture and shared squares first let
/// the survivor choose between climbing and the other actions on the tile.
fn direct_climb(world: &World, at: Point) -> bool {
    world.examine_action(at) == Some("chainfence")
        && world.known_trap(at).is_none()
        && world.build_site(at).is_none()
        && !has_items(world, at)
}

pub(super) fn valid_climb(game: &Session, menu: &super::PanelMenu, at: Point) -> bool {
    let world = &game.mission.world;
    matches!(
        menu.pages.as_slice(),
        [
            _,
            Page {
                key: FENCE,
                row: FENCE
            }
        ]
    ) && climb_key(world, at).is_some()
        && !direct_climb(world, at)
}

fn climb_question(game: &Session, at: Point) -> bool {
    let world = &game.mission.world;
    valid_climb(game, &game.panel, at) || direct_climb(world, at) && climb_key(world, at).is_some()
}

pub(super) fn has_items(world: &World, at: Point) -> bool {
    !world.is_riding()
        && world.can_pick_up_at(at)
        && !world.place_items(TransferPlace::Ground(at)).is_empty()
}

pub(super) fn offers(game: &Session, at: Point) -> Vec<Offer> {
    if (work::PANEL.available)(game) {
        let world = &game.mission.world;
        let mut jobs = world.examine_offers(at);
        if world.examine_action(at) == Some("fireplace") {
            jobs.retain(|o| match o.job.id {
                "start_fire" => false,
                "finger_fire" => o.plan.is_ok(),
                _ => true,
            });
            if let Some(offer) = world.fireplace_ignition(at) {
                jobs.insert(0, offer);
            }
        }
        jobs
    } else {
        Vec::new()
    }
}

fn neighbor_jobs(game: &Session, dir: Direction) -> Vec<Offer> {
    if !(work::PANEL.available)(game) {
        return Vec::new();
    }
    game.mission
        .world
        .work_offers(super::Worker::Survivor, &super::Target::Neighbor(dir))
}

/// Selecting an operable door immediately enters LOOK. A boarded or
/// welded door and a curtain offer the same choices as a local square.
pub(super) fn neighbor_prompt(game: &Session, dir: Direction, language: Language) -> ListPanel {
    let jobs = neighbor_jobs(game, dir);
    if let Some(peek) = peephole_offer(&jobs) {
        return peephole_prompt(peek, language);
    }
    let mut list = ListPanel::new(EXAMINE.id, "");
    if jobs.iter().any(|o| o.job.id == "curtain_tear") {
        curtain_prompt(&mut list, language, &jobs);
        append_jobs(game, &mut list, language, jobs, None);
        list.action('.', language.text("선택", "Select"));
    }
    list
}

fn curtain_prompt(list: &mut ListPanel, language: Language, jobs: &[Offer]) {
    list.title = language
        .text("커튼으로 뭘 할까요?", "Do what with the curtains?")
        .into();
    if !jobs.iter().any(|o| o.job.id == "curtain_peek") {
        let mut row = PanelRow::new(
            NO_PEEK,
            [language.text(
                "닫힌 커튼 사이로 엿보기",
                "Peek through the closed curtains.",
            )],
        );
        // BN shows the muted letter, but registers no peek action.
        row.shortcut = Some('p');
        row.enabled = false;
        list.rows.push(row);
    }
}

/// Keep the normal list for a tree with several uses or a visible trap
/// with its own yes/no question. A hidden trap must not identify itself.
fn forage_question<'a>(world: &World, at: Point, jobs: &'a [Offer]) -> Option<&'a Offer> {
    let [offer] = jobs else {
        return None;
    };
    (matches!(offer.job.id, "forage_search" | "forage_pick")
        && offer.plan.is_ok()
        && world.known_trap(at).is_none()
        && world.build_site(at).is_none())
    .then_some(offer)
}

/// Leave disarming and unfinished construction on the ordinary action list.
pub(super) fn lock_only(world: &World, at: Point) -> bool {
    world.known_trap(at).is_none() && world.build_site(at).is_none()
}

/// Only an indoor peek offer can open BN's two-choice menu. A door that
/// swings open normally skips the question and goes straight to the view.
fn blocked_peephole<'a>(world: &World, at: Point, jobs: &'a [Offer]) -> Option<&'a Offer> {
    peephole_offer(jobs).filter(|_| !world.can_operate_door(at, true))
}

fn peephole_offer(jobs: &[Offer]) -> Option<&Offer> {
    jobs.iter()
        .find(|o| o.job.id == "door_peephole" && o.plan.is_ok())
}

/// BN's unlabelled UILIST entries receive the first two numeric shortcuts.
pub(super) fn peephole_prompt(peek: &Offer, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(
        EXAMINE.id,
        tr("문으로 뭘 할까요?", "Do what with the door?"),
    );
    option(
        &mut list,
        peek.row(),
        '1',
        tr("외시경으로 엿보기.", "Peek through peephole."),
    );
    option(&mut list, OPEN_DOOR, '2', tr("문 열기.", "Open door."));
    list.action('.', tr("선택", "Select"));
    list
}

pub(super) fn choosing_tool(page: &Page) -> bool {
    page.key == CONFIRM_SAFE && page.row == CONFIRM_SAFE
}

/// The second page exists only after agreeing to hack a safe with two
/// usable tools. Recheck both orders when restoring a saved prompt.
pub(super) fn valid_hack_tools(game: &Session, menu: &super::PanelMenu, at: Point) -> bool {
    let world = &game.mission.world;
    matches!(menu.pages.as_slice(), [_, page] if choosing_tool(page))
        && matches!(
            world.examine_action(at),
            Some("gunsafe_el" | "cardreader" | "cardreader_fp")
        )
        && lock_only(world, at)
        && offers(game, at)
            .iter()
            .filter(|o| o.job.id == "hack_lock" && o.plan.is_ok())
            .count()
            == 2
}

/// The other offers of a card reader have a question of their own.
fn hackable(offer: &Offer) -> bool {
    matches!(offer.job.id, "crack_safe" | "hack_lock" | "try_dial")
}

fn safe_menu(game: &Session, at: Point, jobs: &[Offer], language: Language) -> Option<ListPanel> {
    let world = &game.mission.world;
    let question = match (world.examine_action(at)?, jobs.first()?.job.id) {
        ("safe", "crack_safe") => {
            language.text("금고를 따시겠습니까?", "Attempt to crack the safe?")
        }
        ("gunsafe_el", "hack_lock") => {
            language.text("이 금고를 해킹합니까?", "Attempt to hack this safe?")
        }
        ("cardreader" | "cardreader_fp", _) if jobs.iter().any(|o| o.job.id == "hack_lock") => {
            language.text(
                "이 카드 인식기를 해킹합니까?",
                "Attempt to hack this card-reader?",
            )
        }
        _ => return None,
    };
    if !lock_only(world, at) || question::swiping(game, at, jobs) {
        return None;
    }
    let mut list = ListPanel::new(EXAMINE.id, question);
    if game.panel.pages.last().is_some_and(choosing_tool) {
        list.title = language
            .text("어느 해킹툴을 사용합니까?", "Use which hacking tool?")
            .into();
        for (key, offer) in ['a', 'b']
            .into_iter()
            .zip(jobs.iter().filter(|o| hackable(o) && o.plan.is_ok()))
        {
            let label = offer.label.as_ref()?;
            option(
                &mut list,
                offer.row(),
                key,
                language.text(&label.ko, &label.en),
            );
        }
    } else {
        if jobs[0].job.id == "crack_safe" {
            passage(
                &mut list,
                language,
                language
                    .text(
                        "청진기, 강화된 청력 또는 기계공학 기술 5 이상이 필요합니다.",
                        "Uses a stethoscope, augmented hearing, or mechanics skill of 5 or higher.",
                    )
                    .into(),
            );
        }
        query_yn(&mut list, CONFIRM_SAFE, LEAVE, language);
    }
    list.action('.', language.text("선택", "Select"));
    Some(list)
}

fn sign(world: &World, at: Point, language: Language) -> Option<String> {
    world
        .written_sign(at)
        .map(str::to_owned)
        .or_else(|| Some(language.writing(world.annotated_map()?.sign_at(at)?)))
        .filter(|s| !s.trim().is_empty())
}

fn fire(world: &World, at: Point, language: Language) -> Option<String> {
    look::contained_fire(
        language,
        world.map().at(at)?,
        Some((FieldKind::Fire, world.field_at(at, FieldKind::Fire))),
        world.signed_field_age_at(at, FieldKind::Fire),
        world.skill("survival"),
    )
}

/// The confirmation belongs to the still-burning deployed fixture, not
/// another row which happens to be on the same saved square.
pub(super) fn valid_fire_fold(game: &Session, menu: &super::PanelMenu, at: Point) -> bool {
    let [_, page] = menu.pages.as_slice() else {
        return false;
    };
    page.key == CONFIRM_FIRE_FOLD
        && game.mission.world.examine_action(at) == Some("fireplace")
        && game.mission.world.field_at(at, FieldKind::Fire) > 0
        && offers(game, at)
            .iter()
            .any(|o| o.job.id == "fold_furniture" && o.plan.is_ok() && o.row() == page.row)
}

pub(super) fn passage(list: &mut ListPanel, language: Language, text: String) {
    list.passage = Some(Passage::marked(language, &text));
}

pub(super) fn option(list: &mut ListPanel, row: u64, key: char, label: &str) {
    list.rows.push(PanelRow {
        shortcut: Some(key),
        ..PanelRow::new(row, [label])
    });
    list.whole_action(key, label);
}

/// The two answers of a BN `query_yn`.
pub(super) fn query_yn(list: &mut ListPanel, yes: u64, no: u64, language: Language) {
    option(list, yes, 'y', language.text("예", "Yes"));
    option(list, no, 'n', language.text("아니오", "No"));
    list.query_yn(no, language);
}

/// Buttons with a letter have the same effect as choosing their row with Enter.
fn shortcut(job: &str, surface: Option<&str>) -> Option<char> {
    match job {
        "curtain_peek" => Some('p'),
        "curtain_tear" | "transform_furniture" => Some('t'),
        "fold_furniture" if surface == Some("transform") => Some('T'),
        "fold_furniture" if surface == Some("fireplace") => Some('t'),
        "finger_fire" => Some('b'),
        "write_sign" => Some('y'),
        _ => None,
    }
}

fn extra(key: char) -> Option<u64> {
    match key {
        'g' => Some(TAKE),
        'n' => Some(LEAVE),
        'y' => Some(DISARM),
        'e' => Some(DOUSE),
        'u' => Some(GATE),
        'c' => Some(FENCE),
        'f' => Some(FILL),
        'a' => Some(SOW),
        'h' => Some(HARVEST),
        'o' => Some(CONTINUE),
        'd' => Some(REMOVE),
        _ => None,
    }
}

pub(super) fn ready_for_site(game: &Session) -> bool {
    game.mission.world.settlement_enabled()
        && game.mission.recipes().is_some()
        && game.mission.training().is_some()
}

pub(super) fn list(game: &Session, at: Point, language: Language) -> ListPanel {
    let world = &game.mission.world;
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(EXAMINE.id, tr("행동 선택", "Select an action"));
    let Some(cell) = world.map().at(at) else {
        return list;
    };
    if world.is_riding() || world.vehicle_wall(world.player(), at) {
        return list;
    }
    let action = world.examine_action(at).unwrap_or_default();
    let near = at != world.player() && ready_for_site(game);
    if climb_question(game, at) {
        list.title = tr("장애물에 오릅니까?", "Climb obstacle?").into();
        query_yn(&mut list, CONFIRM_CLIMB, LEAVE, language);
        list.action('.', tr("선택", "Select"));
        return list;
    }
    let mut jobs = offers(game, at);
    if let Some(peek) = blocked_peephole(world, at, &jobs) {
        return peephole_prompt(peek, language);
    }
    if let Some(menu) = liquid::list(game, at, &jobs, language) {
        return menu;
    }
    if let Some(menu) = safe_menu(game, at, &jobs, language) {
        return menu;
    }
    if let Some(menu) = portal::list(game, at, &jobs, language) {
        return menu;
    }
    if let Some(menu) = ledge::list(game, at, &jobs, language) {
        return menu;
    }
    if let Some(menu) = stations::list(game, at, &jobs, language) {
        return menu;
    }
    let can_take = has_items(world, at);
    if let Some(question) = question::of(game, at, &jobs, language) {
        return question.list(language, can_take);
    }
    if let Some(offer) = forage_question(world, at, &jobs) {
        let def = cell.furniture.unwrap_or(cell.terrain);
        let name = match language {
            Language::Ko => Language::scenario_korean_tile_name(def),
            _ => language.terrain_or_furniture_name(def),
        };
        list.title = if !world.can_see(at) {
            tr("이곳에서 채집하시겠습니까?", "Forage here?").into()
        } else if offer.job.id == "forage_search" {
            language
                .text(
                    &format!("{name} 속을 뒤지시겠습니까?"),
                    &format!("Forage through {name}?"),
                )
                .to_owned()
        } else {
            language
                .text(
                    &format!("{name} 채집을 시작하시겠습니까?"),
                    &format!("Pick {name}?"),
                )
                .to_owned()
        };
        query_yn(&mut list, offer.row(), LEAVE, language);
        if can_take {
            option(&mut list, TAKE, 'g', tr("물건 줍기", "Get items"));
        }
        list.action('.', tr("선택", "Select"));
        return list;
    }
    // BN reports an empty seasonal harvest immediately. Other interactions,
    // such as digging up a hickory root, are still available.
    jobs.retain(|o| o.job.id != "forage_pick" || o.plan.is_ok());
    let lit = world.field_at(at, FieldKind::Fire) > 0;
    let mut take_first = false;
    match action {
        "curtains" if jobs.iter().any(|o| o.job.id == "curtain_tear") => {
            curtain_prompt(&mut list, language, &jobs);
        }
        "sign" => {
            list.title = tr("표지판", "Sign").into();
            let text = if world.illiterate() {
                tr(
                    "문맹이라서 표지판에 뭐라고 적혀 있는지 읽을 수 없습니다.",
                    "You're illiterate, and can't read the message on the sign.",
                )
                .into()
            } else {
                sign(world, at, language).unwrap_or_else(|| {
                    tr(
                        "표지판 내용을 도저히 읽을 수 없습니다.",
                        "Nothing legible on the sign.",
                    )
                    .to_owned()
                })
            };
            passage(&mut list, language, text);
            jobs.retain(|o| o.plan.is_ok());
        }
        "fireplace" => {
            if valid_fire_fold(game, &game.panel, at) {
                let def = cell.furniture.unwrap_or(cell.terrain);
                let ko = Language::scenario_korean_tile_name(def);
                let en = Language::En.terrain_or_furniture_name(def);
                list.title = language
                    .text(
                        &format!("불이 붙어 있는 {ko}을(를) 정말 거두시겠습니까?"),
                        &format!("Really take down the {en} while it's on fire?"),
                    )
                    .to_owned();
                query_yn(&mut list, CONFIRM_FIRE_FOLD, LEAVE, language);
                list.action('.', tr("선택", "Select"));
                return list;
            }
            option(&mut list, TAKE, 'g', tr("물건 줍기", "Get items"));
            take_first = true;
            if lit {
                if jobs
                    .iter()
                    .any(|o| o.job.id == "extinguish_fireplace" && o.plan.is_ok())
                {
                    option(&mut list, DOUSE, 'e', tr("불 끄기", "Extinguish fire"));
                }
                jobs.retain(|o| o.job.id == "fold_furniture");
                if let Some(text) = fire(world, at, language) {
                    passage(&mut list, language, text);
                }
            } else if let Some(i) = jobs.iter().position(|o| o.job.id == "start_fire") {
                let offer = jobs.remove(i);
                option(&mut list, offer.row(), 'f', tr("불 지피기", "Start a fire"));
            } else {
                let mut row = PanelRow::new(
                    NO_FLAME,
                    [tr(
                        "불을 피울 도구가 필요합니다.",
                        "Start a fire… you'll need a fire source.",
                    )],
                );
                row.shortcut = Some('f');
                row.enabled = false;
                list.rows.push(row);
            }
        }
        "transform" if can_take => {
            option(&mut list, TAKE, 'g', tr("물건 줍기", "Get items"));
            take_first = true;
        }
        "controls_gate" if near => option(
            &mut list,
            GATE,
            'u',
            tr("문 조작 장치 사용", "Use the gate controls"),
        ),
        "chainfence" if climb_key(world, at).is_some() => jobs.clear(),
        "chainfence" if near && cell.terrain.id == "t_chainfence" && cell.furniture.is_none() => {
            jobs.clear();
            option(
                &mut list,
                FENCE,
                'c',
                tr("장애물 오르기", "Climb obstacle?"),
            );
        }
        "dirtmound" if near => option(&mut list, SOW, 'a', tr("씨앗 심기", "Plant seeds")),
        "aggie_plant" if near && flag(cell, "GROWTH_HARVEST") => {
            option(&mut list, HARVEST, 'h', tr("수확하기", "Harvest"));
        }
        _ => {}
    }
    if near
        && world.source_liquid(at).is_some()
        && !matches!(action, "fireplace" | "fluid_grid_fixture")
    {
        option(&mut list, FILL, 'f', tr("용기에 담기", "Fill a container"));
    }

    append_jobs(game, &mut list, language, jobs, Some(at));
    if climb_key(world, at).is_some() {
        let def = cell.furniture.unwrap_or(cell.terrain);
        let ko = Language::scenario_korean_tile_name(def);
        let en = Language::En.terrain_or_furniture_name(def);
        option(
            &mut list,
            FENCE,
            'c',
            language.text(&format!("{ko} 넘기"), &format!("Climb {en}")),
        );
    }
    if action == "sign" {
        option(&mut list, LEAVE, 'n', tr("닫기", "Close"));
    }
    if let Some(site) = world.build_site(at).filter(|_| near && world.can_see(at)) {
        let progress = site.percent;
        list.title = format!(
            "{} ({progress}%)",
            tr("미완성 건설", "Unfinished construction")
        );
        if site.left.is_some() {
            option(
                &mut list,
                CONTINUE,
                'o',
                tr("건설 계속하기", "Continue construction"),
            );
        }
        option(
            &mut list,
            REMOVE,
            'd',
            tr("건설 취소하기", "Cancel construction"),
        );
    } else if let Some(trap) = world
        .known_trap(at)
        .filter(|t| t.difficulty < 99 && world.can_disarm_trap(at) && ready_for_site(game))
    {
        list.title = super::trap::question(trap, language);
        query_yn(&mut list, DISARM, LEAVE, language);
    }
    if !take_first && can_take && !list.rows.is_empty() && action != "curtains" {
        option(&mut list, TAKE, 'g', tr("물건 줍기", "Get items"));
    }
    if !list.rows.is_empty() {
        list.action('.', tr("선택", "Select"));
    }
    list
}

fn append_jobs(
    game: &Session,
    list: &mut ListPanel,
    language: Language,
    jobs: Vec<Offer>,
    at: Option<Point>,
) {
    let tr = |ko, en| language.text(ko, en);
    let mut hotkeys = Vec::new();
    let mut transform = None;
    let world = &game.mission.world;
    let surface = at.and_then(|p| world.examine_action(p));
    let mut take_down = None;
    for offer in &jobs {
        if let Some(key) = shortcut(offer.job.id, surface).filter(|_| offer.plan.is_ok()) {
            if !hotkeys.iter().any(|&(_, found, _)| found == key) {
                hotkeys.push((offer.row(), key, offer.job.id));
                if offer.job.id == "fold_furniture" {
                    take_down = at.and_then(|p| world.map().at(p)?.furniture).map(|def| {
                        let ko = Language::scenario_korean_tile_name(def);
                        let en = language.terrain_or_furniture_name(def);
                        language
                            .text(
                                &format!("{ko} {}", if key == 't' { "거두기" } else { "접기" }),
                                &format!("Take down the {en}"),
                            )
                            .to_owned()
                    });
                }
                if offer.job.id == "transform_furniture" {
                    transform = offer.label.as_ref().map(|label| {
                        language
                            .lookup_inline(&label.en, None, None)
                            .unwrap_or_else(|| language.text(&label.ko, &label.en))
                            .to_owned()
                    });
                }
            }
        }
    }
    let mut work = language.work_rows(game, jobs, None);
    for (id, key, job) in hotkeys {
        if let Some(row) = work.rows.iter_mut().find(|r| r.id == id) {
            let label = match key {
                'p' => tr(
                    "닫힌 커튼 사이로 엿보기",
                    "Peek through the closed curtains.",
                ),
                't' if job == "curtain_tear" => tr("커튼 뜯기", "Tear down the curtains."),
                't' | 'T' if job == "fold_furniture" => {
                    take_down.as_deref().unwrap_or(&row.cells[0])
                }
                't' => transform.as_deref().unwrap_or(&row.cells[0]),
                'b' => tr("CBM으로 불 피우기", "Use a CBM to start a fire"),
                'y' if at
                    .is_some_and(|at| sign(&game.mission.world, at, Language::En).is_some()) =>
                {
                    tr(
                        "표지판에 이미 써있는 문구를 덮어씁니까?",
                        "Overwrite the existing message on the sign?",
                    )
                }
                'y' => tr("표지판에 문구를 더합니까?", "Add a message to the sign?"),
                _ => &row.cells[0],
            }
            .to_owned();
            row.cells[0].clone_from(&label);
            row.shortcut = Some(key);
            list.whole_action(key, label);
        }
    }
    list.rows.extend(work.rows);
    list.marks = work.marks;
}

impl Session<'_> {
    /// BN reports the furniture when leaving the main menu, then reports
    /// the remaining fuel. Declining a takedown only reports the fire.
    fn leave_fireplace(&mut self, at: Point, name: bool) {
        if name {
            self.describe_square(at);
        } else {
            self.cancel();
        }
        let world = &self.mission.world;
        if let (Some(ko), Some(en)) = (fire(world, at, Language::Ko), fire(world, at, Language::En))
        {
            self.examine_message(&ko, &en);
        }
    }

    pub(in crate::controls) fn cancel_fireplace_menu(&mut self) -> bool {
        let Some(menu) = self.panel().filter(|m| m.id == EXAMINE.id) else {
            return false;
        };
        let Some(at) = menu
            .examined_square()
            .filter(|&at| self.mission.world.examine_action(at) == Some("fireplace"))
        else {
            return false;
        };
        let main = menu.pages.len() == 1;
        if !main && !valid_fire_fold(self, menu, at) {
            return false;
        }
        self.leave_fireplace(at, main);
        true
    }

    fn peephole_choice(&mut self, peek: &Offer, row: u64, action: char) -> Result<()> {
        if action == '1' || action == '.' && row == peek.row() {
            return self.submit_examine_work(peek, None);
        }
        ensure!(
            action == '2' || action == '.' && row == OPEN_DOOR,
            "choose a door action"
        );
        // A boarded or welded door has no open transition. Preserve
        // the previous action and report that the door stayed shut.
        self.decline_interaction("이 문은 열 수 없습니다.", "You cannot open this door.");
        Ok(())
    }

    /// Use the movement menu's commit boundary so a slip is recorded once
    /// and an obstructed landing leaves no partial movement command.
    fn examine_climb(&mut self, at: Point) -> Result<()> {
        let world = &self.mission.world;
        let key = climb_key(world, at).context("no climbable obstacle")?;
        let dir = Direction::ALL
            .into_iter()
            .find(|&d| world.player().neighbor(d) == Some(at))
            .context("no adjacent obstacle")?;
        self.begin_mobility()?;
        self.mobility_key(step_key(dir))?;
        if let Err(reason) = self.mobility_key(key) {
            let (ko, en) = match reason.to_string().as_str() {
                "blocked crossing"
                | "blocked landing"
                | "no landing"
                | "no landing past the fence" => (
                    "장애물 너머에 착지할 공간이 없습니다.",
                    "There is no clear landing beyond the obstacle.",
                ),
                "climb straight across the fence" => (
                    "철망 울타리는 정면에서만 넘을 수 있습니다.",
                    "You must climb straight across the fence.",
                ),
                "too tired or injured to climb" => (
                    "너무 지치거나 다쳐서 장애물을 넘을 수 없습니다.",
                    "You are too tired or injured to climb.",
                ),
                _ => (
                    "현재 상태로는 이 장애물을 넘을 수 없습니다.",
                    "You cannot climb this obstacle in your current state.",
                ),
            };
            self.decline_interaction(ko, en);
        } else {
            // A click can reach this choice without passing through Session::key.
            self.settle()?;
        }
        Ok(())
    }

    /// An outside window can offer lock work instead of the curtain menu.
    fn interior_jobs(&self) -> Vec<Offer> {
        let Some(menu) = self.panel().filter(|m| {
            m.id == EXAMINE.id && m.pages.len() == 1 && m.edit.is_none() && m.cursor.is_none()
        }) else {
            return Vec::new();
        };
        if let Some(dir) = menu.examined_neighbor(self) {
            neighbor_jobs(self, dir)
        } else if let Some(at) = menu.examined_square().filter(|&at| {
            matches!(
                self.mission.world.examine_action(at),
                Some("curtains" | "door_peephole")
            )
        }) {
            offers(self, at)
        } else {
            Vec::new()
        }
    }

    /// The global save shortcut yields only to an enabled curtain peek.
    pub(crate) fn examine_peek_available(&self) -> bool {
        self.interior_jobs()
            .iter()
            .any(|o| o.job.id == "curtain_peek" && o.plan.is_ok())
    }

    /// Esc closes the actual curtain or door question, including across
    /// a boundary. The filter editor consumes its own Esc before this.
    pub(in crate::controls) fn cancel_interior_menu(&mut self) -> bool {
        if !self
            .interior_jobs()
            .iter()
            .any(|o| matches!(o.job.id, "curtain_tear" | "door_peephole"))
        {
            return false;
        }
        self.examine_message("아무것도 하지 않습니다.", "Never mind.");
        true
    }

    pub(super) fn examine_work(&mut self, at: Point, offer: &Offer) -> Result<()> {
        let job = offer.job.id;
        if job == "leap" {
            self.open_panel(JUMP.id)?;
            return self.jump_at(at, None);
        }
        let pickup = matches!(job, "open_safe" | "forage_pick" | "forage_search").then_some(at);
        self.submit_examine_work(offer, pickup)
    }

    pub(super) fn peek_neighbor_door(&mut self, dir: Direction) -> Result<()> {
        let jobs = neighbor_jobs(self, dir);
        let peek = peephole_offer(&jobs).context("no accessible peephole")?;
        self.submit_examine_work(peek, None)
    }

    pub(in crate::controls) fn report_fireplace_attempt(&mut self, offer: &Offer) -> Result<()> {
        let world = &self.mission.world;
        let tool = offer
            .order
            .tool
            .and_then(|id| world.instance(id))
            .context("missing firestarter")?;
        let name = |language: Language| said_name(language, world, tool.kind);
        self.observe_message(super::Message::new(
            super::Tone::Plain,
            &format!("{}(으)로 불을 붙여 봅니다…", name(Language::Ko)),
            &format!(
                "You attempt to start a fire with your {}…",
                name(Language::En)
            ),
        ));
        self.notice = None;
        Ok(())
    }

    fn submit_examine_work(&mut self, offer: &Offer, pickup: Option<Point>) -> Result<()> {
        let deed = match offer.order.target {
            super::Target::Square(at) if offer.job.id == "start_fire" => Deed::Square(at),
            _ => Deed::Act('.'),
        };
        self.begin(work::PANEL.id, offer.row(), deed)?;
        if let Some(edit) = &mut self.panel.edit {
            edit.field.push_str(crate::controls::panels::LOOKED);
        }
        if self
            .panel()
            .is_some_and(|m| m.id == work::PANEL.id && m.edit.is_none() && m.pages.is_empty())
        {
            self.cancel();
            if let Some(at) = pickup.filter(|&at| has_items(&self.mission.world, at)) {
                self.pickup_at(at)?;
            }
            if let super::Target::Square(at) = offer.order.target {
                self.ask_again(at, offer.job.id)?;
            }
        }
        Ok(())
    }

    /// Apply the same site command as the homestead menu, preserving the
    /// selected direction and its normal history. Filling and sowing still
    /// ask for the actual vessel or seed.
    fn examine_site(&mut self, at: Point, input: HomesteadInput) -> Result<()> {
        let world = &self.mission.world;
        let here = world.player();
        ensure!(input.available(&self.mission), "unavailable site action");
        let dir = Direction::ALL
            .into_iter()
            .find(|d| here.neighbor(*d) == Some(at));
        self.begin_homestead()?;
        self.homestead.input = input;
        if let Some(dir) = dir {
            self.homestead.target = dir;
        } else {
            self.homestead.underfoot = true;
        }
        if !matches!(input, HomesteadInput::Fill | HomesteadInput::Sow) {
            self.key('.')?;
        }
        Ok(())
    }

    pub(super) fn examine_sowing(&mut self, at: Point) -> Result<()> {
        self.examine_site(at, HomesteadInput::Sow)
    }

    pub(super) fn examine_surface(&mut self, at: Point) -> Result<()> {
        let world = &self.mission.world;
        let cell = world.map().at(at).context("outside the map")?;
        let action = world.examine_action(at).unwrap_or_default();
        if world.is_riding()
            && (cell.furniture.is_some() || !action.is_empty() || world.known_trap(at).is_some())
        {
            self.decline_interaction(
                "탑승 중에는 할 수 없습니다.",
                "You cannot do that while mounted.",
            );
            return Ok(());
        }
        if world.has_translocator_at(at) && (translocator::PANEL.available)(self) {
            let row = translocator::beside(world)
                .into_iter()
                .find(|&(_, p)| p == at)
                .context("no translocator here")?
                .0;
            self.open_panel(translocator::ID)?;
            self.panel.row = Some(row);
            return Ok(());
        }
        #[cfg(feature = "lua")]
        if world.lua_examinable(at) && ready_for_site(self) {
            return self.examine_site(at, HomesteadInput::Examine);
        }
        if world.can_forage_immediately(at) {
            if let Some(offer) = offers(self, at)
                .into_iter()
                .find(|o| o.job.id == "forage_search" && o.plan.is_ok())
            {
                return self.examine_work(at, &offer);
            }
        }
        if action == "transform"
            && !has_items(world, at)
            && !flag(cell, "CLIMBABLE")
            && !flag(cell, "CLIMB_SIMPLE")
        {
            if let [offer] = offers(self, at).as_slice() {
                if offer.job.id == "transform_furniture" && offer.plan.is_ok() {
                    return self.examine_work(at, offer);
                }
            }
        }
        if matches!(
            action,
            "locked_object" | "door_peephole" | "curtains" | "safe" | "gunsafe_el"
        ) && lock_only(world, at)
        {
            if let [offer] = offers(self, at).as_slice() {
                match (offer.job.id, &offer.plan) {
                    ("pry" | "pick_lock" | "pick_lock_bionic" | "try_dial", Ok(_)) => {
                        return self.examine_work(at, offer);
                    }
                    ("crack_safe", Err(reason)) => {
                        self.examine_message(&reason.ko, &reason.en);
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }
        if matches!(action, "toggle_lights" | "open_safe")
            || action == "door_peephole" && world.can_operate_door(at, true)
        {
            if let Some(offer) = offers(self, at).into_iter().find(|o| {
                o.plan.is_ok() && matches!(o.job.id, "light_switch" | "open_safe" | "door_peephole")
            }) {
                return self.examine_work(at, &offer);
            }
        }
        self.mission.prepare_ledge_below(at)?;
        let world = &self.mission.world;
        let near = at != world.player() && ready_for_site(self);
        let jobs = offers(self, at);
        if action == "dirtmound" && near && jobs.is_empty() && lock_only(world, at) {
            return self.examine_mound(at);
        }
        if question::immediate(world, at, &jobs) {
            return self.examine_work(at, &jobs[0]);
        }
        if self.examine_vessel(at)? || self.examine_station(at)? {
            return Ok(());
        }
        let world = &self.mission.world;
        let menu = list(self, at, Language::En);
        if question::unusable_pit(world, at, &jobs) {
            self.examine_feedback(at)?;
            return self.pickup_after_examine(at);
        }
        if let Some(reason) = question::refusal(self, at, &menu, &jobs) {
            self.examine_message(&reason.ko, &reason.en);
            return self.pickup_after_examine(at);
        }
        if !menu.rows.is_empty() {
            if action == "cardreader_fp" && jobs.iter().all(|o| o.job.id == "hack_lock") {
                self.observe_message(super::Message::new(
                    super::Tone::Plain,
                    "\"등록되지 않은 얼굴입니다. 돌아가주십시오.\"",
                    "\"Your face is inadequate.  Please go away.\"",
                ));
            } else if action == "vending" && world.cash_card_balance() == 0 {
                self.observe_message(super::Message::new(
                    super::Tone::Plain,
                    "물건을 구매하려면 현금이나 현금카드가 있어야 합니다.",
                    "You need some money on a cash card to buy things.",
                ));
            }
            self.panel.cursor = None;
            self.panel.pages.push(Page {
                key: Key::Square(at).id(),
                row: 0,
            });
            let usable = menu.rows.iter().find(|r| r.enabled).map(|r| r.id);
            self.panel.row = usable.filter(|_| menu.escape.is_none());
            return Ok(());
        }
        self.examine_feedback(at)?;
        self.pickup_after_examine(at)
    }

    pub(super) fn pickup_after_examine(&mut self, at: Point) -> Result<()> {
        if has_items(&self.mission.world, at) {
            let notice = self.notice.take();
            self.pickup_at(at)?;
            if self.notice.is_none() {
                self.notice = notice;
            }
        }
        Ok(())
    }

    /// An ordinary surface gives the same message on either side of an
    /// area boundary. At a boundary the caller supplies a visible cell.
    pub(super) fn describe_inert_surface(&mut self, cell: Cell<'_>, empty: bool) {
        self.describe_cell(cell);
        if flag(cell, "SEALED") {
            let def = cell.furniture.unwrap_or(cell.terrain);
            let ko = Language::scenario_korean_tile_name(def);
            let en = Language::En.terrain_or_furniture_name(def);
            if flag(cell, "UNSTABLE") {
                self.examine_message(
                    &format!("{ko}은(는) 너무 불안정해서 아무것도 꺼낼 수 없습니다."),
                    &format!("The {en} is too unstable to remove anything."),
                );
            } else {
                self.examine_message(
                    &format!("{ko}은(는) 단단히 밀봉되어 있습니다."),
                    &format!("The {en} is firmly sealed."),
                );
            }
        } else if empty && flag(cell, "CONTAINER") {
            self.examine_message("비어있습니다.", "It is empty.");
        }
    }

    /// Free messages must not enter the recorded command history.
    fn examine_feedback(&mut self, at: Point) -> Result<()> {
        let world = &self.mission.world;
        let cell = world.map().at(at).context("outside the map")?;
        let def = cell.furniture.unwrap_or(cell.terrain);
        let ko = Language::scenario_korean_tile_name(def);
        let en = Language::En.terrain_or_furniture_name(def);
        let action = world.examine_action(at);
        if let Some(trap) = world.known_trap(at).filter(|t| t.difficulty >= 99) {
            let name = Language::En.trap_name(trap);
            let korean = Language::Ko.trap_name(trap);
            self.examine_message(
                &format!("{korean}은(는) 건드리기 너무 위험합니다. 그대로 두는 게 좋겠습니다."),
                &format!("That {name} looks too dangerous to mess with.  Best leave it alone."),
            );
        } else if let Some(text) = fire(world, at, Language::En) {
            let korean = fire(world, at, Language::Ko).unwrap_or_default();
            if action.is_none() {
                self.describe_cell(cell);
            }
            self.examine_message(&korean, &text);
        } else if action.is_none() {
            let empty = world.known_trap(at).is_none()
                && world.item_at(at).is_none()
                && !world.corpses().any(|b| b.position == at);
            self.describe_inert_surface(cell, empty);
        } else if matches!(
            action,
            Some(
                "toilet"
                    | "fluid_grid_fixture"
                    | "water_source"
                    | "clean_water_source"
                    | "liquid_source"
            )
        ) {
            self.liquid_feedback(at, &offers(self, at));
        } else if matches!(
            action,
            Some(
                "harvested_plant"
                    | "harvest_ter"
                    | "harvest_ter_nectar"
                    | "harvest_furn"
                    | "harvest_furn_nectar"
            )
        ) {
            // BN's manual examine follows the empty harvest with iexamine::none.
            let visible = world.can_see(at);
            self.examine_message(
                "현재 수확할 수 있는 것이 없습니다.",
                "Nothing can be harvested from this currently.",
            );
            if visible {
                self.describe_square(at);
            }
        } else if action == Some("door_peephole") && !flag(cell, "OPENCLOSE_INSIDE") {
            self.examine_message(
                "바깥에서 외시경을 들여다볼 수는 없습니다.",
                "You cannot look through the peephole from the outside.",
            );
        } else if matches!(action, Some("locked_object" | "curtains" | "door_peephole")) {
            let jobs = super::square_jobs(world, at);
            let pickable = jobs.iter().any(|o| o.job.id == "pick_lock");
            let weak = jobs.iter().any(|o| {
                o.job.id == "pry"
                    && o.order
                        .tool
                        .and_then(|id| world.instance(id))
                        .is_some_and(|i| i.position.is_none())
            });
            if let Some(reason) = jobs
                .iter()
                .find(|o| o.job.id == "pick_lock_bionic")
                .and_then(|o| o.plan.as_ref().err())
            {
                self.examine_message(&reason.ko, &reason.en);
            }
            match (pickable, weak) {
                (true, true) => self.examine_message(
                    &format!("{ko}은(는) 잠겨 있습니다. 자물쇠를 따거나 더 강한 도구로 비집어 열어야 합니다."),
                    &format!("The {en} is locked.  If only you had something to pick its lock, or a stronger prying tool…"),
                ),
                (true, false) => self.examine_message(
                    &format!("{ko}은(는) 잠겨 있습니다. 비집어 열거나 자물쇠를 딸 도구가 필요합니다."),
                    &format!("The {en} is locked.  If only you had something to pry it or pick its lock…"),
                ),
                (false, true) => self.examine_message(
                    &format!("{ko}은(는) 잠겨 있고, 가진 도구로는 비집어 열 수 없습니다."),
                    &format!("The {en} is locked, and your tools aren't strong enough to pry it open…"),
                ),
                (false, false) => self.examine_message(
                    &format!("{ko}은(는) 잠겨 있습니다. 비집어 열 도구가 필요합니다."),
                    &format!("The {en} is locked.  If only you had something to pry it…"),
                ),
            }
        } else if action == Some("check_power") {
            let grid = world.grid_at(at).unwrap_or_default();
            let (local, capacity) = (grid.stored_kj, grid.capacity_kj);
            let other = grid.available_kj().saturating_sub(local);
            self.examine_message(&format!("전력망에 {local}/{capacity} kJ가 저장되어 있고 {other} kJ에 연결되어 있습니다."),
                &format!("This electric grid locally stores {local} out of {capacity} kJ, and has connections to {other} kJ of electric power."));
        } else {
            self.describe_square(at);
        }
        Ok(())
    }

    pub(in crate::controls) fn examine_choice(&mut self, row: u64, action: char) -> Result<()> {
        if self.panel.dispose.is_some() {
            return self.dispose_choice(row, action);
        }
        if self.panel.examined_npc().is_some() {
            return self.npc_choice(row, action);
        }
        if let Some((id, at)) = self.panel.examined_vehicle() {
            return self.vehicle_examine_choice(id, at, row, action);
        }
        if self.panel.edge_vehicle_page().is_some() {
            return self.edge_vehicle_choice(row, action);
        }
        if let Some((key, _)) = super::trap::examined(self, &self.panel) {
            ensure!(
                action == '.' && (row == key || row == key - 1),
                "invalid trap choice"
            );
            if row == key {
                return self.begin(EXAMINE.id, key, Deed::Act('d'));
            }
            self.cancel();
            return Ok(());
        }
        if let Some(dir) = self.panel.examined_neighbor(self) {
            let jobs = neighbor_jobs(self, dir);
            if let Some(peek) = peephole_offer(&jobs) {
                return self.peephole_choice(peek, row, action);
            }
            let offer = jobs
                .iter()
                .find(|o| {
                    o.plan.is_ok()
                        && if action == '.' {
                            o.row() == row
                        } else {
                            shortcut(o.job.id, None) == Some(action)
                        }
                })
                .context("unavailable curtain action")?;
            return self.submit_examine_work(offer, None);
        }
        let at = self
            .panel
            .examined_square()
            .context("choose a square first")?;
        let world = &self.mission.world;
        let here = world.player();
        ensure!(
            adjacent(here, at) && !world.vehicle_wall(here, at),
            "that square is out of reach"
        );
        let jobs = offers(self, at);
        if let Some(offer) = jobs.iter().find(|o| {
            o.job.id == "start_fire" && (action == 'f' || action == '.' && row == o.row())
        }) {
            if let Err(reason) = &offer.plan {
                self.report_fireplace_attempt(offer)?;
                self.examine_message(&reason.ko, &reason.en);
                return Ok(());
            }
            return self.examine_work(at, offer);
        }
        if valid_fire_fold(self, &self.panel, at) {
            if action == 'n' || action == '.' && row == LEAVE {
                self.leave_fireplace(at, false);
                return Ok(());
            }
            ensure!(
                action == 'y' || action == '.' && row == CONFIRM_FIRE_FOLD,
                "confirm taking down the burning fixture"
            );
            let offer = jobs
                .iter()
                .find(|o| o.row() == self.panel.pages[1].row)
                .context("missing deployed fireplace")?;
            return self.examine_work(at, offer);
        }
        if let Some(peek) = blocked_peephole(world, at, &jobs) {
            return self.peephole_choice(peek, row, action);
        }
        if let Some(menu) = liquid::list(self, at, &jobs, Language::En) {
            return self.liquid_choice(at, &jobs, &menu, row, action);
        }
        if let Some(menu) = ledge::list(self, at, &jobs, Language::En) {
            return self.ledge_choice(at, &jobs, &menu, row, action);
        }
        if let Some(menu) = stations::list(self, at, &jobs, Language::En) {
            return self.station_choice(at, &jobs, &menu, row, action);
        }
        if let Some(menu) = portal::list(self, at, &jobs, Language::En) {
            return self.portal_choice(at, &jobs, &menu, row, action);
        }
        if let Some(menu) = safe_menu(self, at, &jobs, Language::En) {
            let row = menu
                .rows
                .iter()
                .find(|r| {
                    if action == '.' {
                        r.id == row
                    } else {
                        r.shortcut == Some(action)
                    }
                })
                .context("no such safe action")?
                .id;
            if row == LEAVE {
                self.cancel();
                return Ok(());
            }
            let mut enabled = jobs.iter().filter(|o| hackable(o) && o.plan.is_ok());
            if row != CONFIRM_SAFE {
                let offer = enabled
                    .find(|o| o.row() == row)
                    .context("unavailable hacking tool")?;
                return self.examine_work(at, offer);
            }
            let Some(offer) = enabled.next() else {
                let reason = jobs
                    .iter()
                    .filter(|o| hackable(o))
                    .find_map(|o| o.plan.as_ref().err())
                    .context("no reason to refuse")?;
                self.examine_message(&reason.ko, &reason.en);
                return Ok(());
            };
            if enabled.next().is_none() {
                return self.examine_work(at, offer);
            }
            self.panel.pages.push(Page { key: row, row });
            self.panel.read = 0;
            self.panel.filter.clear();
            self.panel.row = Some(offer.row());
            return Ok(());
        }
        let forage = forage_question(world, at, &jobs);
        let asked = question::of(self, at, &jobs, Language::En).map(|q| q.row);
        let row = if action == '.' {
            row
        } else if let Some(row) = asked.filter(|_| action == 'y') {
            row
        } else if action == 'y' && climb_question(self, at) {
            CONFIRM_CLIMB
        } else {
            jobs.iter()
                .find(|o| {
                    shortcut(o.job.id, world.examine_action(at)) == Some(action) && o.plan.is_ok()
                })
                .or_else(|| forage.filter(|_| action == 'y'))
                .map(Offer::row)
                .or_else(|| extra(action))
                .context("choose an interaction")?
        };
        // `pick` already checked the action, including availability of hotkeys.
        if let Some(offer) = jobs.iter().find(|o| o.row() == row && o.plan.is_ok()) {
            if offer.job.id == "fold_furniture"
                && world.examine_action(at) == Some("fireplace")
                && world.field_at(at, FieldKind::Fire) > 0
            {
                self.panel.pages.push(Page {
                    key: CONFIRM_FIRE_FOLD,
                    row,
                });
                self.panel.row = None;
                self.panel.read = 0;
                self.panel.filter.clear();
                return Ok(());
            }
            return self.examine_work(at, offer);
        }
        use HomesteadInput::*;
        match row {
            TAKE if world.examine_action(at) == Some("fireplace") => {
                self.leave_fireplace(at, true);
                self.pickup_after_examine(at)
            }
            TAKE => self.pickup_at(at),
            LEAVE if question::asks_hack_next(self, at, &jobs) => self.refuse_swipe(at),
            LEAVE if world.examine_action(at) == Some("pedestal_wyrm") => {
                self.examine_message(
                    "돌 눈 조각을 받침대에 그대로 두기로 합니다…",
                    "You decided to leave the petrified eye on the pedestal…",
                );
                Ok(())
            }
            LEAVE if forage.is_some() || asked.is_some() || climb_question(self, at) => {
                if world.can_see(at) {
                    self.describe_square(at);
                } else {
                    self.cancel();
                }
                self.pickup_after_examine(at)
            }
            LEAVE => {
                self.cancel();
                Ok(())
            }
            CONTINUE | REMOVE => {
                let dir = Direction::ALL
                    .into_iter()
                    .find(|d| here.neighbor(*d) == Some(at))
                    .context("no adjacent construction")?;
                self.begin_homestead()?;
                self.homestead_key(step_key(dir))?;
                self.key(if row == CONTINUE { '>' } else { '-' })
            }
            DISARM => self.examine_site(at, Disarm),
            DOUSE => {
                let offer = jobs
                    .iter()
                    .find(|o| o.job.id == "extinguish_fireplace" && o.plan.is_ok())
                    .context("no fire in this fireplace")?;
                self.examine_work(at, offer)
            }
            GATE => self.examine_site(at, Gate),
            FENCE if climb_key(world, at).is_some() => {
                self.panel.pages.push(Page { key: row, row });
                self.panel.read = 0;
                self.panel.filter.clear();
                self.panel.row = None;
                Ok(())
            }
            CONFIRM_CLIMB => self.examine_climb(at),
            FENCE => self.examine_site(at, Fence),
            FILL => self.examine_site(at, Fill),
            SOW => self.examine_site(at, Sow),
            HARVEST => self.examine_site(at, Harvest),
            _ => bail!("no such interaction"),
        }
    }
}
