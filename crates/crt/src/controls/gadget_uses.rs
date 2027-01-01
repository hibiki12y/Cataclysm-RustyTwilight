//! The uses of the carried tools that ask for more than Enter: mops, markers,
//! paint, ladders, radio mods, remote controls, RC cars, canister grenades,
//! electronic handcuffs, the genome sampler and the mind splicer kit. They
//! share the list and the panel of the use menu.
//!
//! A row of a further page holds everything that its choice needs, so a replay
//! can decide from the row alone: the kind of page, the colour, the tool and
//! the square or the other item.

use anyhow::{bail, ensure, Context, Result};
use crt_core::{character::RadioChannel, DoseNote, GenomeScan, Inscription, ItemUse, Point, World};

use super::{
    panels::{After, Deed, Said, Step},
    uses::{questions::Question, PANEL},
    PanelMenu, Session,
};
use crate::{
    messages::Message,
    view::{
        marks::Tone,
        names::said_languages,
        panels::{ListPanel, PanelRow},
        uses::note_words,
        Language,
    },
};

/// Fields of a row, from the top: 4 bits of page, 4 of colour, 24 of tool and
/// 32 of square or item. Rows of the first page are below `1 << 60`.
const PAGE_SHIFT: u64 = 60;
const COLOR_SHIFT: u64 = 56;
const TOOL_SHIFT: u64 = 32;
const TOOL_LIMIT: u64 = 1 << 24;
const PAYLOAD_LIMIT: u64 = 1 << 32;
/// BN `string_input_popup` of an inscription.
const TEXT_LIMIT: usize = 128;

/// Rows of the paint page whose colour is for the items on the square.
const ON_ITEMS: u64 = 7;
/// The answers of a page that asks yes or no.
const YES: u64 = 1;
const NO: u64 = 2;
/// The colour of [`Page::Ask`] also holds the question, above the answer.
const QUESTION_SHIFT: u32 = 2;
/// Colours that a painting tool offers.
pub(crate) const COLORS: &[(&str, &str)] = &[
    ("red", "빨간색"),
    ("orange", "오렌지"),
    ("yellow", "노란색"),
    ("green", "녹색"),
    ("blue", "파란색"),
    ("black", "검은색"),
    ("white", "하얀색"),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Page {
    /// Writing on a square.
    Ink,
    /// What to put on a square with a painting tool.
    Paint,
    /// The items that a marker can write on.
    Items,
    /// The items that a radio mod fits.
    Mods,
    /// The RC cars that a remote control can take.
    Cars,
    /// The items that go onto an RC car.
    Load,
    /// The devices for the genome sample of the creature beside the survivor.
    /// The colour is the place of its square among the neighbours.
    Drives,
    /// The data cards for the copy of a memory.
    Cards,
    /// Whether to bury a trap on a square. The colour is the answer.
    Bury,
    /// BN's question about a use. See [`Question`].
    Ask,
    /// Select what to change on a color-switching can.
    Painter,
    Layer,
    Swatch,
}

/// The number of each page in a row, in rising order. The number
/// `tool_uses::ITEM_PAGE` of the same panel must stay above them.
const PAGES: [(u64, Page); 13] = [
    (1, Page::Ink),
    (2, Page::Paint),
    (3, Page::Items),
    (4, Page::Mods),
    (5, Page::Cars),
    (6, Page::Load),
    (7, Page::Drives),
    (8, Page::Cards),
    (9, Page::Bury),
    (10, Page::Ask),
    (11, Page::Painter),
    (12, Page::Layer),
    (13, Page::Swatch),
];
const _: () = assert!(PAGES[PAGES.len() - 1].0 < super::tool_uses::ITEM_PAGE >> PAGE_SHIFT);

#[derive(Clone, Copy, Eq, PartialEq)]
struct Key {
    page: Page,
    color: u64,
    tool: u64,
    payload: u64,
}

impl Key {
    fn new(page: Page, tool: u64, payload: u64) -> Option<Self> {
        (tool < TOOL_LIMIT && payload < PAYLOAD_LIMIT).then_some(Self {
            page,
            color: 0,
            tool,
            payload,
        })
    }

    fn row(self) -> u64 {
        let known = PAGES.iter().find(|(_, page)| *page == self.page);
        let page = known.map_or(1, |&(number, _)| number);
        page << PAGE_SHIFT | self.color << COLOR_SHIFT | self.tool << TOOL_SHIFT | self.payload
    }

    /// The row with this answer.
    fn answered(self, answer: u64) -> Self {
        let question = self.color >> QUESTION_SHIFT << QUESTION_SHIFT;
        Self {
            color: question | answer,
            ..self
        }
    }

    fn yes(self) -> bool {
        self == self.answered(YES)
    }

    fn read(row: u64) -> Option<Self> {
        let known = PAGES.iter().find(|(page, _)| *page == row >> PAGE_SHIFT);
        Some(Self {
            page: known?.1,
            color: row >> COLOR_SHIFT & 0xf,
            tool: row >> TOOL_SHIFT & (TOOL_LIMIT - 1),
            payload: row & (PAYLOAD_LIMIT - 1),
        })
    }
}

/// The page that asks whether to bury the trap `tool` on a square.
pub(super) fn bury_page(tool: u64, at: Point) -> Option<Step> {
    Key::new(Page::Bury, tool, packed(at)).map(|key| Step::Page(key.row()))
}

/// The page with BN's question about a use. `payload` is the place of the
/// action, or the square that the use is for.
pub(super) fn ask_page(question: Question, item: u64, payload: u64) -> Option<Step> {
    let key = Key::new(Page::Ask, item, payload)?;
    let color = (question as u64) << QUESTION_SHIFT;
    Some(Step::Page(Key { color, ..key }.row()))
}

/// As [`ask_page`], for a use on a square.
pub(super) fn ask_page_at(question: Question, item: u64, at: Point) -> Option<Step> {
    ask_page(question, item, packed(at))
}

fn packed(at: Point) -> u64 {
    u64::from(at.x) << 16 | u64::from(at.y)
}

pub(super) fn square(payload: u64) -> Point {
    Point {
        x: (payload >> 16) as u16,
        y: payload as u16,
    }
}

/// The actions of BN that this file answers.
const OWN: &[&str] = &[
    "MOP",
    "inscribe",
    "paint_stuff",
    "paint_stuff_cfg",
    "LADDER",
    "RADIO_MOD",
    "RADIOCONTROL",
    "RADIOCAR",
    "RADIOCARON",
    "countdown",
    "EHANDCUFFS",
    "cloning_syringe",
    "MIND_SPLICER",
];

fn refused<T>(ko: &str, en: &str) -> Result<T> {
    Err(Said(Message::new(Tone::Warn, ko, en)).into())
}

fn good(game: &mut Session, ko: &str, en: &str) {
    game.tell(Message::new(Tone::Good, ko, en));
}

pub(super) fn name(language: Language, world: &World, id: u64) -> String {
    if let Some(label) = crate::view::names::label(world, id) {
        return label;
    }
    let item = world.instance(id);
    item.map_or_else(
        || "?".to_owned(),
        |it| crate::view::names::said_name(language, world, it.kind).to_owned(),
    )
}

/// Whether the row belongs here: a row of a further page, or a use of a tool
/// that this file answers.
pub(crate) fn owns(world: &World, row: u64, item: u64, slot: usize) -> bool {
    row >> PAGE_SHIFT != 0
        || world
            .use_action(item, slot)
            .is_some_and(|(_, action)| OWN.contains(&action.action.as_str()))
}

pub(crate) fn choose(
    game: &mut Session,
    row: u64,
    item: u64,
    slot: usize,
    deed: &Deed,
) -> Result<Step> {
    if let Some(key) = Key::read(row) {
        return on_page(game, key, deed);
    }
    let world = &game.mission.world;
    let (_, action) = world.use_action(item, slot).context("no such item")?;
    let action = action.action.clone();
    let listed = world
        .item_uses()
        .iter()
        .any(|it| it.item == item && it.slot == slot && it.denial.is_none());
    ensure!(listed, "the item cannot be used now");
    let player = world.player();
    let page = |page, payload| {
        Key::new(page, item, payload)
            .map(|key| Step::Page(key.row()))
            .context("too many items")
    };
    match (action.as_str(), deed) {
        ("MOP", Deed::Act('.')) => mop(game, item),
        ("inscribe" | "paint_stuff" | "LADDER", Deed::Act('.')) => {
            Ok(Step::Square { from: player })
        }
        ("paint_stuff_cfg", Deed::Act('.')) => match world.painter_config(item) {
            Some(true) => page(Page::Painter, 0),
            Some(false) => page(Page::Layer, 0),
            None => bail!("this tool has no paint settings"),
        },
        ("inscribe", Deed::Act('i')) => page(Page::Items, 0),
        ("inscribe" | "paint_stuff" | "LADDER", &Deed::Square(at)) => {
            if at.x.abs_diff(player.x) > 1 || at.y.abs_diff(player.y) > 1 {
                return refused(
                    "바로 옆 칸만 고를 수 있습니다.",
                    "Choose a square next to you.",
                );
            }
            match action.as_str() {
                "inscribe" => page(Page::Ink, packed(at)),
                "paint_stuff" if !world.paint_strips_only(item) => page(Page::Paint, packed(at)),
                "paint_stuff" => paint(game, item, at, ""),
                _ => ladder(game, item, at),
            }
        }
        ("cloning_syringe", Deed::Act('.')) => Ok(Step::Square { from: player }),
        ("cloning_syringe", &Deed::Square(at)) => sample_genome(game, item, at, None),
        ("MIND_SPLICER", Deed::Act('.')) => page(Page::Cards, 0),
        ("RADIO_MOD", Deed::Act('.')) => page(Page::Mods, 0),
        ("RADIOCONTROL", Deed::Act('.')) => {
            if world.rc_controller().is_some() {
                game.mission.world.stop_rc_control()?;
                good(
                    game,
                    "RC카 조종을 그만둡니다.",
                    "You stop controlling the RC car.",
                );
                return Ok(Step::Changed);
            }
            match world.active_rc_cars().as_slice() {
                [] => refused(
                    "범위 내 지면에서 작동 중인 RC카가 없습니다.",
                    "No active RC cars on ground and in range.",
                ),
                &[car] => take_control(game, item, car),
                _ => page(Page::Cars, 0),
            }
        }
        ("RADIOCONTROL", Deed::Act(button @ '1'..='3')) => press(game, item, *button),
        ("RADIOCAR", Deed::Act('.')) => {
            if world.clone().turn_on_rc_car(item).is_err() {
                return refused(
                    "RC카의 배터리가 다 된 것 같습니다.",
                    "The RC car's batteries seem to be dead.",
                );
            }
            game.mission.world.turn_on_rc_car(item)?;
            good(game, "RC카를 켭니다.", "You turn on the RC car.");
            Ok(Step::Changed)
        }
        ("RADIOCARON", Deed::Act('.')) => {
            game.mission.world.turn_off_rc_car(item)?;
            good(game, "RC카를 끕니다.", "You turned off your RC car.");
            Ok(Step::Changed)
        }
        ("RADIOCAR", Deed::Act('l')) => page(Page::Load, 0),
        ("RADIOCAR", Deed::Act('u')) => {
            let Some(&bomb) = world.rc_car_payload(item).first() else {
                return refused("실린 것이 없습니다.", "Nothing is on the car.");
            };
            game.mission.world.disarm_rc_car(item, bomb)?;
            good(
                game,
                "RC카를 무장해제시킵니다.",
                "You disarmed your RC car.",
            );
            Ok(Step::Changed)
        }
        ("countdown", Deed::Act('.')) => {
            let ko_held = name(Language::Ko, world, item);
            let en_held = name(Language::En, world, item);
            game.mission.world.use_item_on(item, slot, None)?;
            good(
                game,
                &format!("{ko_held} 핀을 뽑았다."),
                &format!("You pull the pin on the {en_held}."),
            );
            Ok(Step::Changed)
        }
        ("EHANDCUFFS", Deed::Act('.')) => {
            let locked = world.cuffs_state(item).is_some();
            game.mission.world.use_item_on(item, slot, None)?;
            let note = if locked {
                DoseNote::CuffsClamped
            } else {
                DoseNote::CuffsDischarged
            };
            let words = |language| note_words(language, &game.mission.world, note);
            let message = Message::new(Tone::Warn, &words(Language::Ko), &words(Language::En));
            game.tell(message);
            Ok(Step::Changed)
        }
        _ => bail!("no such action"),
    }
}

fn mop(game: &mut Session, tool: u64) -> Result<Step> {
    let mopped = game.mission.world.use_mop(tool)?;
    if mopped == 0 {
        return refused(
            "그곳에는 닦을 것이 없습니다.",
            "There's nothing to mop there.",
        );
    }
    good(game, "액체를 닦아냅니다.", "You mop up the spill.");
    Ok(Step::Changed)
}

fn ladder(game: &mut Session, tool: u64, at: Point) -> Result<Step> {
    if game.mission.world.place_ladder(tool, at).is_err() {
        return refused("그곳에 놓을 수 없습니다.", "Can't place it there.");
    }
    good(game, "사다리를 설치했습니다.", "You set down the ladder.");
    Ok(Step::Then(After::Map))
}

/// Take a genome sample from the creature on an adjacent square.
fn sample_genome(game: &mut Session, item: u64, at: Point, drive: Option<u64>) -> Result<Step> {
    let world = &mut game.mission.world;
    let [ko, en] = [Language::Ko, Language::En].map(|l| name(l, world, item));
    let (tone, said_ko, said) = match world.sample_genome(item, at, drive)? {
        GenomeScan::NoCreature => {
            return refused("해당 위치에 개체가 없습니다.", "There's no creature there.")
        }
        GenomeScan::NoStorage => {
            return refused(
                "유전자 데이터를 저장할 USB 드라이브 또는 암호화되지 않은 SD 카드가 필요합니다.",
                "You need a USB drive or unencrypted SD card to store genetic data.",
            )
        }
        GenomeScan::ChooseDrive(_) => {
            let place = beside(world.player()).position(|p| p == Some(at));
            let color = place.context("choose an adjacent square")? as u64;
            let key = Key::new(Page::Drives, item, 0).context("too many items")?;
            return Ok(Step::Page(Key { color, ..key }.row()));
        }
        GenomeScan::Failed => (
            Tone::Warn,
            format!("{ko}(이)가 커다란 오류음을 내뱉습니다! 충분한 샘플을 모으는데 실패했습니다."),
            format!("The {en} emits a loud error beep!  You failed to gather a sufficient sample."),
        ),
        GenomeScan::Invalid => (
            Tone::Plain,
            format!(
                "{ko}(이)가 오류음을 두 번 내뱉습니다. 이 개체에서 유효한 샘플을 얻을 수 없습니다."
            ),
            format!("The {en} emits two error beeps.  This creature can't provide a valid sample."),
        ),
        GenomeScan::Known => (
            Tone::Plain,
            "해당 개체의 게놈은 이미 스캔되었습니다.".to_owned(),
            "That creature's genome has already been scanned.".to_owned(),
        ),
        GenomeScan::Stored {
            species,
            held,
            needed,
        } => {
            let data = world.map().catalog();
            let [who_ko, who] = said_languages().map(|l| l.monster_name_by_id(data, &species));
            let (state_ko, state) = if held >= needed {
                (
                    "샘플 작업이 완료되었습니다.".into(),
                    "Sample is complete.".into(),
                )
            } else {
                (
                    format!("과정: 게놈 샘플 {held}/{needed}만큼 진행 중."),
                    format!("Progress: {held}/{needed} for genome sample."),
                )
            };
            (
                Tone::Good,
                format!("{ko}(이)가 부드러운 삑 소리를 냅니다. {who_ko}의 샘플을 수집하는데 성공했습니다! {state_ko}"),
                format!("The {en} beeps softly.  You successfully gathered a sample from the {who}! {state}"),
            )
        }
    };
    game.tell(Message::new(tone, &said_ko, &said));
    Ok(Step::Then(After::Map))
}

/// The nine squares that a hand reaches, always in the same order.
fn beside(from: Point) -> impl Iterator<Item = Option<Point>> {
    (-1..=1).flat_map(move |y| {
        (-1..=1).map(move |x| {
            Some(Point {
                x: from.x.checked_add_signed(x)?,
                y: from.y.checked_add_signed(y)?,
            })
        })
    })
}

/// Copy the memory of the casualty below onto a data card.
fn splice_mind(game: &mut Session, kit: u64, card: u64) -> Result<Step> {
    let mut next = game.mission.world.clone();
    let done = next.splice_mind(kit, card)?;
    game.mission.clear_work_reports();
    game.mission.last = None;
    game.mission.world = next;
    if game.mission.world.hp() == 0 {
        game.mission.phase = crate::mission::Phase::Dead;
    }
    game.tell(if done {
        Message::new(
            Tone::Good,
            "...마침내 기억 저장소를 찾아냈습니다. 키트가 바이오닉 내부 데이터의 복사본을 만들었습니다.",
            "…you finally find the memory banks. The kit makes a copy of the data inside the bionic.",
        )
    } else {
        Message::new(
            Tone::Warn,
            "마인드 스플라이서 키트 사용을 멈췄습니다.",
            "You stop using the mind splicer.",
        )
    });
    Ok(Step::Then(After::Map))
}

fn paint(game: &mut Session, tool: u64, at: Point, color: &str) -> Result<Step> {
    let world = &mut game.mission.world;
    // The brush takes the paint off the things on the square as well.
    let painted = world
        .paintable_items(at)
        .iter()
        .any(|&id| world.item_paint_layers(id) != (None, None));
    if color.is_empty() && painted {
        world.paint_items(tool, at, "")?;
        if !world
            .tile_mark(at)
            .is_some_and(crt_core::TileMark::has_paint)
        {
            good(game, "칠을 벗겨 냈습니다.", "You strip the paint.");
            return Ok(Step::Then(After::Map));
        }
    }
    if color.is_empty()
        && !world
            .tile_mark(at)
            .is_some_and(crt_core::TileMark::has_paint)
    {
        return refused(
            "거기에는 지울 칠이 없습니다.",
            "There is no paint to remove there.",
        );
    }
    world.paint_tile(tool, at, color)?;
    if color.is_empty() {
        good(game, "칠을 벗겨 냈습니다.", "You strip the paint.");
    } else {
        good(game, "바닥을 칠했습니다.", "You paint the floor.");
    }
    Ok(Step::Then(After::Map))
}

fn take_control(game: &mut Session, controller: u64, car: u64) -> Result<Step> {
    let world = &mut game.mission.world;
    if world.clone().take_rc_control(controller, car).is_err() {
        return refused(
            "조종기의 전지가 다 된 것 같습니다.",
            "The remote control's batteries seem to be dead.",
        );
    }
    world.take_rc_control(controller, car)?;
    good(
        game,
        "RC카를 조종합니다. 이동키가 자동차를 움직입니다.",
        "You take control of the RC car. Movement keys drive it.",
    );
    Ok(Step::Then(After::Map))
}

fn press(game: &mut Session, controller: u64, button: char) -> Result<Step> {
    let channel = match button {
        '1' => RadioChannel::Red,
        '2' => RadioChannel::Blue,
        _ => RadioChannel::Green,
    };
    let world = &mut game.mission.world;
    if world.radio_carried_bomb(channel).is_some() {
        return refused(
            "가진 폭탄이 터집니다. 먼저 내려놓으세요.",
            "Your bomb would explode. Place it down first.",
        );
    }
    if world
        .clone()
        .emit_radio_signal(controller, channel)
        .is_err()
    {
        return refused(
            "조종기의 전지가 다 된 것 같습니다.",
            "The remote control's batteries seem to be dead.",
        );
    }
    world.emit_radio_signal(controller, channel)?;
    good(game, "찰칵.", "Click.");
    Ok(Step::Changed)
}

fn on_page(game: &mut Session, key: Key, deed: &Deed) -> Result<Step> {
    let row = key.row();
    let listed = rows(game, key, Language::En)
        .iter()
        .any(|r| r.id == row && r.enabled);
    ensure!(listed, "this row is gone");
    let tool = key.tool;
    match (key.page, deed) {
        (Page::Bury | Page::Ask, Deed::Act(answer @ ('.' | 'y' | 'n'))) => {
            let yes = match answer {
                '.' => key.yes(),
                answer => *answer == 'y',
            };
            match Question::read(key.color >> QUESTION_SHIFT).filter(|_| key.page == Page::Ask) {
                Some(question) => question.answer(game, tool, key.payload, yes),
                None => super::uses::traps::set(game, tool, square(key.payload), yes),
            }
        }
        (Page::Ink, Deed::Act('.')) => Ok(ink_text(&game.mission.world, square(key.payload))),
        (Page::Painter | Page::Layer | Page::Swatch, Deed::Act('.')) => painter::choose(game, key),
        (Page::Paint, Deed::Act('.')) => match key.color.checked_sub(1) {
            None => Ok(ink_text(&game.mission.world, square(key.payload))),
            Some(color) => {
                let at = square(key.payload);
                let world = &mut game.mission.world;
                let choice = color % ON_ITEMS;
                let color = world
                    .painter_color(tool)
                    .or_else(|| COLORS.get(choice as usize).map(|&(en, _)| en))
                    .context("no such colour")?
                    .to_owned();
                if key.color > ON_ITEMS {
                    world.paint_items(tool, at, &color)?;
                    good(game, "물건을 칠했습니다.", "You paint the items.");
                    return Ok(Step::Then(After::Map));
                }
                paint(game, tool, at, &color)
            }
        },
        (Page::Ink | Page::Paint, Deed::Text { field, text }) if field == "ink" => {
            let at = square(key.payload);
            let world = &mut game.mission.world;
            if text.trim().is_empty() && !world.tile_mark(at).is_some_and(|m| m.text.is_some()) {
                return refused("지울 글이 없습니다.", "There is nothing to rub out.");
            }
            world.inscribe_tile(tool, at, text)?;
            if text.trim().is_empty() {
                good(game, "글을 지웠습니다.", "You rub out the writing.");
            } else {
                good(game, "바닥에 글을 썼습니다.", "You write on the floor.");
            }
            Ok(Step::Then(After::Map))
        }
        (Page::Items, Deed::Act(action @ ('.' | 'n'))) => {
            let world = &game.mission.world;
            let state = world.item_state(key.payload);
            let (field, label, old) = if *action == '.' {
                (
                    "label",
                    ("붙일 이름", "Label"),
                    state.and_then(|s| s.label()),
                )
            } else {
                ("note", ("적을 메모", "Note"), state.and_then(|s| s.note()))
            };
            Ok(Step::Text {
                field,
                label,
                text: old.unwrap_or_default().to_owned(),
                limit: TEXT_LIMIT,
            })
        }
        (Page::Items, Deed::Text { field, text }) => {
            let what = match field.as_str() {
                "label" => Inscription::Label,
                "note" => Inscription::Note,
                _ => bail!("no such field"),
            };
            if game
                .mission
                .world
                .clone()
                .inscribe_item(tool, key.payload, what, text)
                .is_err()
            {
                return refused("그렇게는 적을 수 없습니다.", "You cannot write that.");
            }
            game.mission
                .world
                .inscribe_item(tool, key.payload, what, text)?;
            good(game, "물건에 글을 새겼습니다.", "You inscribe the item.");
            Ok(Step::Changed)
        }
        (Page::Mods, Deed::Act(button @ '1'..='3')) => {
            let channel = match button {
                '1' => RadioChannel::Red,
                '2' => RadioChannel::Blue,
                _ => RadioChannel::Green,
            };
            if game.mission.world.radio_channel(key.payload) == Some(channel) {
                return refused(
                    "이미 그 신호로 개조되어 있습니다.",
                    "It is modified this way already.",
                );
            }
            game.mission
                .world
                .install_radio_mod(tool, key.payload, channel)?;
            good(
                game,
                "무선 장치를 달았습니다.",
                "You modify it with a radio mod.",
            );
            Ok(Step::Then(After::Map))
        }
        (Page::Drives, Deed::Act('.')) => {
            let from = game.mission.world.player();
            let at = beside(from).nth(key.color as usize).flatten();
            sample_genome(game, tool, at.context("no such square")?, Some(key.payload))
        }
        (Page::Cards, Deed::Act('.')) => splice_mind(game, tool, key.payload),
        (Page::Cars, Deed::Act('.')) => take_control(game, tool, key.payload),
        (Page::Load, Deed::Act('.')) => {
            if game
                .mission
                .world
                .clone()
                .load_rc_car(tool, key.payload)
                .is_err()
            {
                return refused(
                    "RC카에 실을 수 없습니다.",
                    "You cannot put that on the car.",
                );
            }
            let ko_held = name(Language::Ko, &game.mission.world, key.payload);
            let en_held = name(Language::En, &game.mission.world, key.payload);
            game.mission.world.load_rc_car(tool, key.payload)?;
            good(
                game,
                &format!("RC카에 {ko_held}을(를) 장착합니다."),
                &format!("You armed your RC car with {en_held}."),
            );
            Ok(Step::Then(After::Map))
        }
        _ => bail!("no such action"),
    }
}

fn ink_text(world: &World, at: Point) -> Step {
    let old = world.tile_mark(at).and_then(|mark| mark.text.clone());
    Step::Text {
        field: "ink",
        label: ("바닥에 쓸 글", "Write on the floor"),
        text: old.unwrap_or_default(),
        limit: TEXT_LIMIT,
    }
}

fn rows(game: &Session, key: Key, language: Language) -> Vec<PanelRow> {
    let world = &game.mission.world;
    let tr = |ko: &str, en: &str| language.text(ko, en).to_owned();
    let entry = |payload: u64, color: u64, cells: [String; 3], detail: String| {
        let id = Key::new(key.page, key.tool, payload).map(|k| Key { color, ..k }.row())?;
        let mut row = PanelRow::new(id, cells);
        row.detail = detail;
        Some(row)
    };
    // Carried things, without the tool itself.
    let carried = || {
        world
            .instances()
            .filter(|it| it.position.is_none() && it.id != key.tool)
    };
    match key.page {
        Page::Ink => {
            let old = world.tile_mark(square(key.payload));
            let old = old.and_then(|mark| mark.text.clone()).unwrap_or_default();
            entry(
                key.payload,
                0,
                [tr("글 쓰기", "Write"), old.clone(), String::new()],
                tr(
                    "Enter로 글을 씁니다. 비우면 지웁니다.",
                    "Enter writes. An empty text rubs it out.",
                ),
            )
            .into_iter()
            .collect()
        }
        Page::Painter | Page::Layer | Page::Swatch => painter::rows(world, key, language),
        Page::Paint => {
            let write = entry(
                key.payload,
                0,
                [tr("글 쓰기", "Write"), String::new(), String::new()],
                tr("바닥에 글을 씁니다.", "Write on the floor."),
            );
            let configured = world.painter_color(key.tool);
            let swatches = || {
                COLORS
                    .iter()
                    .take(if configured.is_some() {
                        1
                    } else {
                        COLORS.len()
                    })
                    .map(|&(en, ko)| {
                        configured
                            .and_then(|color| language.paint_name(world, color))
                            .unwrap_or_else(|| tr(ko, en))
                    })
            };
            let colors = swatches().zip(1..).filter_map(|(name, color)| {
                entry(
                    key.payload,
                    color,
                    [tr("칠하기", "Paint"), name, String::new()],
                    tr("바닥을 이 색으로 칠합니다.", "Paint the floor this colour."),
                )
            });
            let things = !world.paintable_items(square(key.payload)).is_empty();
            let on_items = swatches()
                .zip(ON_ITEMS + 1..)
                .filter(|_| things)
                .filter_map(|(name, color)| {
                    entry(
                        key.payload,
                        color,
                        [tr("물건 칠하기", "Paint items"), name, String::new()],
                        tr(
                            "이 칸의 물건을 이 색으로 칠합니다.",
                            "Paint the items there this colour.",
                        ),
                    )
                });
            write.into_iter().chain(colors).chain(on_items).collect()
        }
        Page::Items => carried()
            .filter_map(|it| {
                let note = world.item_state(it.id).and_then(|s| s.note());
                let note = note.map_or_else(String::new, |note| {
                    format!("{}: {note}", tr("메모", "Note"))
                });
                entry(
                    it.id,
                    0,
                    [
                        name(language, world, it.id),
                        format!("×{}", it.count),
                        String::new(),
                    ],
                    note,
                )
            })
            .collect(),
        Page::Mods => carried()
            .filter(|it| {
                world.radio_channel(it.id).is_some()
                    || world
                        .item_definition(it.kind)
                        .is_some_and(|def| def.flags.contains("RADIO_MODABLE"))
            })
            .filter_map(|it| {
                let now = match world.radio_channel(it.id) {
                    Some(RadioChannel::Red) => tr("빨간색", "Red"),
                    Some(RadioChannel::Blue) => tr("파란색", "Blue"),
                    Some(RadioChannel::Green) => tr("녹색", "Green"),
                    None => String::new(),
                };
                entry(
                    it.id,
                    0,
                    [name(language, world, it.id), now, String::new()],
                    tr(
                        "1 빨강, 2 파랑, 3 초록 신호",
                        "1 red, 2 blue, 3 green signal",
                    ),
                )
            })
            .collect(),
        Page::Cars => world
            .active_rc_cars()
            .into_iter()
            .filter_map(|id| {
                let at = world.instance(id)?.position?;
                entry(
                    id,
                    0,
                    [
                        name(language, world, id),
                        format!("{}, {}", at.x, at.y),
                        String::new(),
                    ],
                    tr("이 자동차를 조종합니다.", "Take control of this car."),
                )
            })
            .collect(),
        Page::Drives => {
            let at = beside(world.player()).nth(key.color as usize).flatten();
            let scan = at.and_then(|at| world.clone().sample_genome(key.tool, at, None).ok());
            let Some(GenomeScan::ChooseDrive(drives)) = scan else {
                return Vec::new();
            };
            let cells = |id| [name(language, world, id), String::new(), String::new()];
            drives
                .into_iter()
                .filter_map(|id| entry(id, key.color, cells(id), String::new()))
                .collect()
        }
        Page::Cards => {
            let status = world.convoy_status();
            let cells = |id| [name(language, world, id), String::new(), String::new()];
            status
                .filter(|s| s.kit == key.tool)
                .into_iter()
                .flat_map(|s| s.cards)
                .filter_map(|id| entry(id, 0, cells(id), String::new()))
                .collect()
        }
        Page::Bury | Page::Ask => [(YES, tr("예", "Yes")), (NO, tr("아니오", "No"))]
            .into_iter()
            .filter_map(|(answer, word)| {
                let cells = [word, String::new(), String::new()];
                let color = key.answered(answer).color;
                entry(key.payload, color, cells, String::new())
            })
            .collect(),
        Page::Load => carried()
            .filter(|it| world.clone().load_rc_car(key.tool, it.id).is_ok())
            .filter_map(|it| {
                entry(
                    it.id,
                    0,
                    [
                        name(language, world, it.id),
                        format!("×{}", it.count),
                        String::new(),
                    ],
                    tr("RC카에 싣습니다.", "Put it on the RC car."),
                )
            })
            .collect(),
    }
}

/// The page above the use menu, if one is open.
pub(crate) fn page(game: &Session, menu: &PanelMenu, language: Language) -> Option<ListPanel> {
    let key = Key::read(menu.pages.last()?.key)?;
    let tr = |ko, en| language.text(ko, en);
    let asked;
    let title = match key.page {
        Page::Ink => tr("바닥에 쓰기", "Write on the floor"),
        Page::Paint => tr("칠하기", "Paint"),
        Page::Painter => tr("칠하기 설정", "Configure Painter"),
        Page::Layer => tr("칠할 부분 선택", "Paint Which Layer"),
        Page::Swatch => tr("색 선택", "Choose Color"),
        Page::Items => tr("어떤 물건에 글을 새기겠습니까?", "Inscribe which item?"),
        Page::Mods => tr("개조할 물건", "Modify which item?"),
        Page::Cars => tr("조종할 자동차", "Choose car to control"),
        Page::Load => tr("실을 물건", "Load which item?"),
        Page::Drives => tr(
            "게놈 샘플을 어느 장치에 저장할까요?",
            "Store genome sample on which device?",
        ),
        Page::Cards => tr("저장 매체 선택", "Select storage media"),
        Page::Bury => super::uses::traps::question(&game.mission.world, key.tool, language),
        Page::Ask => {
            let question = Question::read(key.color >> QUESTION_SHIFT)?;
            asked = question.words(&game.mission.world, key.tool, key.payload, language)?;
            &asked
        }
    };
    let mut list = ListPanel::new(PANEL.id, title);
    list.rows = rows(game, key, language);
    if list.rows.is_empty() {
        list.empty = Some(tr("고를 수 있는 물건이 없습니다.", "Nothing to choose.").into());
        return Some(list);
    }
    match key.page {
        Page::Items => {
            list.action('.', tr("이름", "Label"));
            list.action('n', tr("메모", "Note"));
        }
        Page::Mods => {
            list.action('1', tr("빨간색", "Red"));
            list.action('2', tr("파란색", "Blue"));
            list.action('3', tr("녹색", "Green"));
        }
        Page::Bury | Page::Ask => {
            list.action('.', tr("결정", "Choose"));
            list.action('y', tr("예", "Yes"));
            list.action('n', tr("아니오", "No"));
            list.query_yn(key.answered(NO).row(), language);
        }
        _ => list.action('.', tr("결정", "Choose")),
    }
    Some(list)
}

/// What Enter does on a row of this file, with Korean words for BN's menu.
fn words(world: &World, it: &ItemUse, language: Language) -> Option<(String, String)> {
    let tr = |ko: &str, en: &str| language.text(ko, en).to_owned();
    Some(match it.action.action.as_str() {
        "MOP" => (
            tr("걸레질", "Mop"),
            tr(
                "주변에 흘린 것을 닦습니다.",
                "Mop up the spills around you.",
            ),
        ),
        "inscribe" => (
            tr("글 새기기", "Write"),
            tr(
                "Enter 바닥에, i 물건에 씁니다.",
                "Enter writes on a square, i on an item.",
            ),
        ),
        "paint_stuff_cfg" => (
            tr("칠하기 설정", "Configure Painter"),
            painter::settings(world, it.item, language),
        ),
        "paint_stuff" if world.paint_strips_only(it.item) => (
            tr("칠 벗기기", "Strip paint"),
            tr("칠한 바닥을 골라 벗깁니다.", "Choose a painted square."),
        ),
        "paint_stuff" => (
            tr("칠하기", "Paint"),
            tr(
                "옆 칸을 골라 칠하거나 씁니다.",
                "Choose a square next to you.",
            ),
        ),
        "LADDER" => (
            tr("사다리 놓기", "Set down"),
            tr(
                "옆 빈 칸에 사다리를 놓습니다.",
                "Set it on an empty square.",
            ),
        ),
        "RADIO_MOD" => (
            tr("무선 장치 달기", "Modify item"),
            tr("개조할 물건을 고릅니다.", "Choose the item to modify."),
        ),
        "RADIOCONTROL" => {
            let enter = if world.rc_controller().is_some() {
                tr("Enter 조종 그만", "Enter stops the control")
            } else {
                tr("Enter 자동차 조종", "Enter takes control of a car")
            };
            let buttons = tr("1·2·3 신호 보내기", "1-3 send a signal");
            (
                tr("무선 조종", "Remote control"),
                format!("{enter}, {buttons}."),
            )
        }
        "RADIOCAR" => {
            let load = match world.rc_car_payload(it.item).first() {
                Some(&bomb) => format!(
                    "{} {}",
                    tr("u 떼기:", "u takes off"),
                    name(language, world, bomb)
                ),
                None => tr("l 폭탄 싣기", "l loads a bomb"),
            };
            (
                tr("켜기", "Turn on"),
                format!("{}, {load}.", tr("Enter 켜기", "Enter turns it on")),
            )
        }
        "RADIOCARON" => (
            tr("끄기", "Turn off"),
            tr("RC카를 끕니다.", "Turn off the RC car."),
        ),
        "countdown" => (
            tr("안전핀 뽑기", "Arm grenade"),
            tr("5초 뒤에 터져 나옵니다.", "It goes off after 5 seconds."),
        ),
        _ => return None,
    })
}

/// Name the rows of this file and add the keys of the chosen one.
pub(crate) fn decorate(
    world: &World,
    uses: &[ItemUse],
    chosen: Option<&ItemUse>,
    list: &mut ListPanel,
    language: Language,
) {
    let tr = |ko, en| language.text(ko, en);
    for it in uses.iter().filter(|it| it.denial.is_none()) {
        let Some((action, detail)) = words(world, it, language) else {
            continue;
        };
        let id = crate::controls::uses::row(it);
        if let Some(row) = list.rows.iter_mut().find(|row| Some(row.id) == id) {
            row.cells[1] = action.clone();
            row.detail = format!("{action}: {detail}");
        }
    }
    let Some(it) = chosen.filter(|it| it.denial.is_none()) else {
        return;
    };
    match it.action.action.as_str() {
        "inscribe" => list.action('i', tr("물건에", "Item")),
        "RADIOCONTROL" => {
            list.action('1', tr("빨간색", "Red"));
            list.action('2', tr("파란색", "Blue"));
            list.action('3', tr("녹색", "Green"));
        }
        "RADIOCAR" if world.rc_car_payload(it.item).is_empty() => {
            list.action('l', tr("싣기", "Load"));
        }
        "RADIOCAR" => list.action('u', tr("떼기", "Take off")),
        _ => {}
    }
}

mod painter;

#[cfg(test)]
mod tests;
