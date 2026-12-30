//! Active stacks take input. The opposite side is a read-only preview.
use super::*;
use crate::{
    controls::{
        transfer::advanced::{item, prompt_kind, Area, Nearby, TransferMenu},
        Sort,
    },
    view::panels::Passage,
};
use crt_core::{gates, PlaceLoad};
use serde::Serialize;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct TransferView {
    pub active: usize,
    pub labels: [String; 2],
    pub locations: [String; 2],
    /// The order of each pane.
    pub sorts: [String; 2],
    pub loads: [PlaceLoad; 2],
    /// Both panes in words, for the terminal.
    #[serde(skip)]
    pub heads: [String; 2],
    pub other: Vec<Vec<String>>,
    pub other_filter: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<&'static str>,
}

fn area_name(area: Area, language: Language) -> String {
    match area {
        Area::Around => language.text("주변 지역", "Surrounding area").to_owned(),
        Area::Inventory => language.text("소지품", "Inventory").to_owned(),
        Area::Ground(n) => {
            let index = "789456123"
                .find(char::from(b'0' + n))
                .expect("keypad square");
            let (ko, en) = SQUARES[index];
            language.text(ko, en).into()
        }
        Area::Cargo(digit) => format!("{} {}", language.text("화물", "Cargo"), digit),
    }
}

/// BN gives a weight five columns.
fn kilograms(mg: u64) -> String {
    let kg = mg as f64 / 1e6;
    match kg {
        _ if kg >= 10_000.0 => "9999".into(),
        _ if kg >= 1000.0 => format!("{kg:.0}"),
        _ if kg >= 100.0 => format!("{kg:.1}"),
        _ => format!("{kg:.2}"),
    }
}

/// `format_volume` rounds up, so that a small item is never without volume.
fn liters(ml: u64) -> String {
    match ml {
        0..=99_999 => {
            let hundredths = ml.div_ceil(10);
            format!("{}.{:02}", hundredths / 100, hundredths % 100)
        }
        _ => {
            let tenths = ml.div_ceil(100).min(99_999);
            format!("{}.{}", tenths / 10, tenths % 10)
        }
    }
}

/// Where a pane is and what it holds, of what it can hold.
fn pane_heads(labels: &[String; 2], loads: &[PlaceLoad; 2], language: Language) -> [String; 2] {
    let sides = [("왼쪽", "Left"), ("오른쪽", "Right")].map(|(ko, en)| language.text(ko, en));
    let pad = |text: &str, all: [&str; 2]| {
        let most = all.map(UnicodeWidthStr::width).into_iter().max();
        " ".repeat(most.unwrap_or(0) - text.width())
    };
    let of = |now: String, limit: Option<String>| match limit {
        Some(limit) => format!("{now}/{limit}"),
        None => now,
    };
    [0, 1].map(|i| {
        let load = &loads[i];
        format!(
            "{}{}  {}{}  {} kg  {} L",
            sides[i],
            pad(sides[i], sides),
            labels[i],
            pad(&labels[i], [&labels[0], &labels[1]]),
            of(kilograms(load.weight_mg), load.capacity_mg.map(kilograms)),
            of(liters(load.volume_ml), load.capacity_ml.map(liters)),
        )
    })
}

fn order_name(sort: Sort, language: Language) -> &'static str {
    match sort {
        Sort::Name => language.text("이름", "name"),
        Sort::Weight => language.text("무게", "weight"),
        Sort::Volume => language.text("부피", "volume"),
        Sort::Id => language.text("기본", "unsorted"),
    }
}

fn rows(
    game: &Session,
    menu: &PanelMenu,
    panes: &TransferMenu,
    nearby: &Nearby,
    view: &View,
    other: bool,
) -> Vec<PanelRow> {
    panes
        .groups(nearby, &menu.filter, other)
        .into_iter()
        .filter_map(|(place, ids)| {
            let world = nearby.view(place);
            let id = ids[0];
            let first = item_row(id)?;
            let at = nearby_place_name(&game.mission.world, place, view.language);
            let count = ids
                .iter()
                .map(|&id| world.item_units(id))
                .fold(0_u32, u32::saturating_add);
            let mut label = name_on(view, &game.mission, world, id);
            if world.item_favorite(id) {
                label.insert_str(0, "★ ");
            }
            let (weight, volume) = ids
                .iter()
                .map(|&id| world.transfer_dimensions(id, world.item_units(id)))
                .fold((0_u64, 0_u64), |(mg, ml), (w, v)| (mg + w, ml + v));
            let detail = format!("{label} · ×{count} · {at}");
            let cells = [
                label,
                format!("×{count}"),
                at,
                kilograms(weight),
                liters(volume),
            ];
            let mut row = PanelRow::new(first, cells);
            row.detail = detail;
            Some(row)
        })
        .collect()
}

pub(super) fn list(
    game: &Session,
    menu: &PanelMenu,
    panes: &TransferMenu,
    language: Language,
) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let nearby = Nearby::new(world);
    let view = View {
        language,
        color: false,
    };
    let mut list = ListPanel::new(PANEL.id, tr("고급 소지품", "Advanced inventory"));
    if let Some(page) = menu.pages.last() {
        let Ok((place, _)) = nearby.group(page.row) else {
            return list;
        };
        let world = nearby.view(place);
        if let Some(it) = item(world, page.row / 2) {
            list.title = name_on(&view, &game.mission, world, it.id);
            let (mg, ml) = world.transfer_dimensions(it.id, world.item_units(it.id));
            let mut paragraphs = vec![format!("{} g · {ml} ml", mg / 1000)];
            if let Some(text) = language.item_description(&game.mission, world, it) {
                let parts = text.split('\n').filter(|part| !part.trim().is_empty());
                paragraphs.extend(parts.map(str::to_owned));
            }
            list.passage = Some(Passage {
                paragraphs,
                words: [
                    tr("설명", "Description").to_owned(),
                    tr("쪽", "Page").to_owned(),
                ],
                read: menu.read,
                ..Passage::default()
            });
        }
        return list;
    }
    let mut areas = [panes.active, panes.other];
    let mut sorts = [panes.sort, panes.other_sort];
    let mut loads = [
        nearby.load(panes.active, panes.other),
        nearby.load(panes.other, panes.active),
    ];
    if panes.right {
        areas.reverse();
        sorts.reverse();
        loads.reverse();
    }
    let labels = areas.map(|a| area_name(a, language));
    list.transfer = Some(TransferView {
        active: usize::from(panes.right),
        locations: areas.map(Area::key),
        heads: pane_heads(&labels, &loads, language),
        labels,
        sorts: sorts.map(|sort| order_name(sort, language).to_owned()),
        loads,
        other: rows(game, menu, panes, &nearby, &view, true)
            .into_iter()
            .map(|row| row.cells)
            .collect(),
        other_filter: panes.other_filter.clone(),
        prompt: menu.edit.as_ref().map(prompt_kind),
    });
    list.rows = rows(game, menu, panes, &nearby, &view, false);
    if list.rows.is_empty() {
        list.empty = Some(tr("물품이 없습니다.", "No items here.").into());
    }
    list.whole_action('h', tr("왼쪽", "Left"));
    list.whole_action('l', tr("오른쪽", "Right"));
    list.whole_action('i', tr("소지품", "Inventory"));
    list.whole_action('a', tr("주변 전체", "Surroundings"));
    for n in [7, 8, 9, 4, 5, 6, 1, 2, 3] {
        let area = Area::Ground(n);
        if nearby.place(area).is_some() || nearby.place(Area::Cargo(n)).is_some() {
            list.whole_action(char::from(b'0' + n), area_name(area, language));
        }
    }
    if nearby.toggled(panes.active).is_some() {
        list.whole_action('v', tr("화물칸/바닥", "Cargo/ground"));
    }
    if !menu.filter.is_empty() {
        list.whole_action('x', tr("필터 초기화", "Reset filter"));
    }
    let order = order_name(panes.sort, language);
    list.whole_action('o', format!("{} · {order}", tr("정렬", "Sort")));
    if !list.rows.is_empty() {
        // A whole action is validated with row zero even for a selected stack.
        list.whole_action('z', tr("모두 이동…", "Move all…"));
    }
    if let Some(row) = menu.row.filter(|&id| list.rows.iter().any(|r| r.id == id)) {
        let id = row / 2;
        list.action('.', tr("하나 이동", "Move one"));
        list.action('m', tr("수량 지정", "Move quantity"));
        list.action('g', tr("묶음 이동", "Move stack"));
        list.action('e', tr("조사", "Examine"));
        if world.in_wave(gates::UI_PICKUP_RULES) {
            list.action(
                'u',
                if world.item_favorite(id) {
                    tr("즐겨찾기 해제", "Unfavorite")
                } else {
                    tr("즐겨찾기", "Favorite")
                },
            );
            list.action('n', tr("자동 줍기 전환", "Toggle auto-pickup"));
        }
    }
    list
}
