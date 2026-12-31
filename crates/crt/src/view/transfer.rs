//! The transfer list as data, and what the game says after a transfer and
//! after hauling.
mod advanced;
pub(crate) use advanced::TransferView;

use crt_core::{
    HaulBlock, NearbyPlace, Point, TransferPlace as Place, TransferReport, TransferStays, World,
};

use super::{
    items::vessel_drink, marks::Tone, messages::picked_up, panels::ListPanel, panels::PanelRow,
    Language, View,
};
use crate::{
    controls::{
        transfer::{item_row, place_row, square_code, PANEL},
        PanelMenu, Session,
    },
    messages::Message,
    mission::Mission,
    translate::Tongue,
};

const SQUARES: [(&str, &str); 9] = [
    ("북서", "NW"),
    ("북", "N"),
    ("북동", "NE"),
    ("서", "W"),
    ("발밑", "Floor"),
    ("동", "E"),
    ("남서", "SW"),
    ("남", "S"),
    ("남동", "SE"),
];

fn place_name(world: &World, place: Place, language: Language) -> String {
    let tr = |ko, en| language.text(ko, en);
    match place {
        Place::Bag => tr("가방", "Bag").to_owned(),
        Place::Ground(at) => {
            let code = square_code(world, at).wrapping_sub(1);
            let (ko, en) = usize::try_from(code)
                .ok()
                .and_then(|i| SQUARES.get(i))
                .copied()
                .unwrap_or(("지면", "Ground"));
            tr(ko, en).to_owned()
        }
        Place::Hold { vehicle, part } => {
            format!("{} #{vehicle}-{part}", tr("화물", "Hold"))
        }
    }
}

/// A parked floor uses its own coordinates. Its label is the offset from
/// the survivor, including diagonal directions at a corner of the map.
fn nearby_place_name(world: &World, place: NearbyPlace, language: Language) -> String {
    if let (Some(dir), Place::Ground(_)) = (place.edge, place.place) {
        let at = Point { x: 1, y: 1 }.neighbor(dir).expect("adjacent square");
        let (ko, en) = SQUARES[usize::from(3 * at.y + at.x)];
        return language.text(ko, en).to_owned();
    }
    place_name(world, place.place, language)
}

pub(crate) fn list(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    if let Some(panes) = &menu.transfer {
        return advanced::list(game, menu, panes, language);
    }
    let tr = |ko, en| language.text(ko, en);
    let mission = &game.mission;
    let world = &mission.world;
    let title = if world.hauling() {
        tr("옮기기 · 끌기 켜짐", "Transfer · hauling")
    } else {
        tr("옮기기", "Transfer")
    };
    let view = View {
        language,
        color: false,
    };
    let mut list = ListPanel::new(PANEL.id, title);
    for place in world.transfer_places() {
        let groups = world.place_groups(place);
        if groups.is_empty() && place != Place::Bag {
            continue;
        }
        let at = place_name(world, place, language);
        let count: u32 = groups
            .iter()
            .flatten()
            .map(|&id| world.item_units(id))
            .fold(0, u32::saturating_add);
        let cells = [
            tr("전부", "All").to_owned(),
            format!("×{count}"),
            at.clone(),
        ];
        let mut row = PanelRow::new(place_row(world, place), cells);
        row.detail = tr(
            "이곳의 물품을 모두 옮깁니다. 찾기로 숨긴 것도 옮깁니다.",
            "Moves everything here, also what the search hides.",
        )
        .to_owned();
        list.rows.push(row);
        for group in groups {
            let Some(id) = item_row(group[0]) else {
                continue;
            };
            let count: u32 = group.iter().map(|&id| world.item_units(id)).sum();
            let cells = [
                name(&view, mission, group[0]),
                format!("×{count}"),
                at.clone(),
            ];
            let mut row = PanelRow::new(id, cells);
            row.detail = format!("{} · {at}", row.cells[0]);
            list.rows.push(row);
        }
    }
    list.action('.', tr("옮기기", "Move"));
    list.action('x', tr("다른 칸", "Square"));
    list.action('c', tr("개수와 곳", "Count, place"));
    list.action('v', tr("화물칸", "Hold"));
    list.action('h', tr("끌기", "Haul"));
    list.action('b', tr("가방", "Bag"));
    list.action('f', tr("발밑", "Floor"));
    list
}

fn name(view: &View, game: &Mission, id: u64) -> String {
    name_on(view, game, &game.world, id)
}

fn name_on(view: &View, game: &Mission, world: &World, id: u64) -> String {
    match world.instance(id).or_else(|| world.cargo_item(id)) {
        Some(item) => {
            let mut name = view.own_name(world, id, view.item(game, item.kind).1);
            if let Some((drink, servings)) = vessel_drink(world, id) {
                name.fill(&view.language.counted_item(world, drink, servings.into()));
            }
            // Magazines of one type differ by their rounds.
            let magazine = world.map().catalog().magazine_stats(item.kind).is_some();
            match world.magazine_load(id) {
                Some((_, rounds)) => format!("{name} ({rounds})"),
                None if magazine => format!("{name} (0)"),
                None => name.to_string(),
            }
        }
        None => String::new(),
    }
}

fn reason(reason: Option<TransferStays>) -> (&'static str, &'static str) {
    match reason {
        Some(TransferStays::NoRoom) => ("자리가 없습니다.", "No room."),
        Some(TransferStays::TooHeavy) => ("너무 무겁습니다.", "Too heavy."),
        Some(TransferStays::TooMany) => ("물품이 너무 많습니다.", "Too many items."),
        Some(TransferStays::Fixed) => ("옮길 수 없는 물품입니다.", "Cannot be moved."),
        Some(TransferStays::Interrupted) => ("방해를 받아 멈췄습니다.", "Interrupted."),
        Some(TransferStays::Theirs) => ("남의 물건입니다.", "Not yours."),
        None => ("옮길 물품이 없습니다.", "Nothing to move."),
    }
}

fn warning((ko, en): (&str, &str)) -> Message {
    Message::new(Tone::Warn, ko, en)
}

/// A transfer that moved nothing.
pub(crate) fn stayed(report: TransferReport) -> Message {
    let (ko, en) = reason(report.reason);
    match report.left {
        0 => warning((ko, en)),
        left => warning((
            &format!("{left}개를 옮기지 못했습니다. {ko}"),
            &format!("Nothing moved, left {left}. {en}"),
        )),
    }
}

pub(crate) fn same_place() -> Message {
    warning((
        "가져올 곳과 넣을 곳이 같습니다.",
        "Source and destination are the same.",
    ))
}

pub(crate) fn cannot_put() -> Message {
    warning((
        "거기에는 물품을 둘 수 없습니다.",
        "You can't put items there.",
    ))
}

pub(crate) fn no_hold() -> Message {
    warning(("손이 닿는 화물칸이 없습니다.", "No cargo hold in reach."))
}

/// The only hold in reach is the source.
pub(crate) fn no_other_hold() -> Message {
    warning((
        "손이 닿는 다른 화물칸이 없습니다.",
        "No other cargo hold in reach.",
    ))
}

pub(crate) fn no_hold_there() -> Message {
    warning((
        "그 칸에는 손이 닿는 화물칸이 없습니다.",
        "No cargo hold in reach on that square.",
    ))
}

/// Why hauling does not start, in BN's words.
pub(crate) fn no_haul(block: HaulBlock) -> Message {
    warning(match block {
        HaulBlock::Shell => (
            "껍데기 안에서는 끌 수 없습니다.",
            "You cannot haul in your shell.",
        ),
        HaulBlock::Riding => (
            "타고 있는 동안에는 끌 수 없습니다.",
            "You cannot haul while riding.",
        ),
        HaulBlock::Vehicle => (
            "차량 내부로 아이템을 끌고 갈 수 없습니다.",
            "You cannot haul inside vehicles.",
        ),
        HaulBlock::DeepWater => (
            "깊은 물 속에 있는 동안 아이템을 끌고 갈 수 없습니다.",
            "You cannot haul while in deep water.",
        ),
        HaulBlock::NoItems => (
            "이곳에 물품을 끌어놓을 수 없습니다.",
            "You cannot haul items here.",
        ),
        HaulBlock::Nothing => (
            "여기에 끌고 갈 아이템이 없습니다.",
            "There are no items to haul here.",
        ),
    })
}

pub(crate) fn moved(world: &World, to: Place, report: TransferReport) -> Message {
    moved_nearby(
        world,
        NearbyPlace {
            edge: None,
            place: to,
        },
        report,
    )
}

pub(crate) fn moved_nearby(world: &World, to: NearbyPlace, report: TransferReport) -> Message {
    outcome(world, to, report, reason(report.reason))
}

/// A transfer that the player stopped, with the words of the question.
pub(crate) fn stopped(
    world: &World,
    to: NearbyPlace,
    report: TransferReport,
    reason: &Message,
) -> Message {
    let why = [Language::Ko, Language::En].map(|language| reason.text(language));
    outcome(world, to, report, why.into())
}

/// The rest of a list or of a haul that something ended.
pub(crate) fn left_behind(left: u32, reason: Option<&Message>) -> Message {
    let (ko, en) = match reason {
        Some(reason) => (reason.text(Language::Ko), reason.text(Language::En)),
        None => self::reason(Some(TransferStays::Interrupted)),
    };
    warning((
        &format!("{left}개를 남겼습니다. {ko}"),
        &format!("Left {left}. {en}"),
    ))
}

fn outcome(world: &World, to: NearbyPlace, report: TransferReport, why: (&str, &str)) -> Message {
    let TransferReport {
        moved, left, kind, ..
    } = report;
    // BN says the same of all that goes to the survivor.
    if let Some(kind) = kind.filter(|_| to.edge.is_none() && to.place == Place::Bag) {
        let said = |language| picked_up(language, world, kind, moved);
        let (ko, en) = (said(Tongue::bundled_korean()), said(Language::En));
        if left == 0 {
            return Message::new(Tone::Good, &ko, &en);
        }
        return Message::new(
            Tone::Warn,
            &format!("{ko}. {left}개를 남겼습니다. {}", why.0),
            &format!("{en}. Left {left}. {}", why.1),
        );
    }
    let ko = nearby_place_name(world, to, Language::Ko);
    let en = nearby_place_name(world, to, Language::En);
    if left == 0 {
        return Message::new(
            Tone::Good,
            &format!("{ko}: {moved}개를 옮겼습니다."),
            &format!("Moved {moved} to {en}."),
        );
    }
    Message::new(
        Tone::Warn,
        &format!("{ko}: {moved}개를 옮기고 {left}개를 남겼습니다. {}", why.0),
        &format!("Moved {moved}, left {left}. {}", why.1),
    )
}

/// The answer to the switch of the transfer list.
pub(crate) fn hauled(world: &World, on: bool) -> Message {
    match (on, world.weapon().is_some()) {
        (true, false) => Message::new(Tone::Good, "물품을 끌기 시작합니다.", "You start hauling."),
        (true, true) => Message::new(
            Tone::Warn,
            "물품을 끌기 시작합니다. 손에 든 것이 있어 더 느립니다.",
            "You start hauling. Your hands are full, so it is slower.",
        ),
        (false, _) => Message::new(Tone::Good, "물품 끌기를 멈췄습니다.", "You stop hauling."),
    }
}

/// What the last action did to the hauled items. A plain step says nothing.
pub(super) fn haul_news(world: &World) -> Vec<Message> {
    let Some(report) = world.haul_report() else {
        return Vec::new();
    };
    let mut news = Vec::new();
    let mut tell = |tone, ko: String, en: String| news.push(Message::new(tone, &ko, &en));
    let crt_core::HaulReport {
        spilled,
        left,
        lost,
        stopped,
        ..
    } = *report;
    if left > 0 {
        tell(
            Tone::Warn,
            format!("{left}개를 끌지 못하고 남겼습니다."),
            format!("{left} left behind."),
        );
    }
    if spilled > 0 {
        tell(
            Tone::Warn,
            format!("{spilled}개가 옆 칸으로 밀려났습니다."),
            format!("{spilled} spilled to nearby squares."),
        );
    }
    if lost > 0 {
        tell(
            Tone::Danger,
            format!("놓을 자리가 없어 {lost}개를 잃었습니다."),
            format!("No room anywhere: {lost} lost."),
        );
    }
    if stopped {
        tell(
            Tone::Warn,
            "물품 끌기를 멈췄습니다.".into(),
            "You stop hauling.".into(),
        );
    }
    news
}
