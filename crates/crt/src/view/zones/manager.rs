//! BN's Y manager separates saved zones, the type picker and the editor.
use super::*;

pub(super) fn actions(
    game: &Session,
    menu: &PanelMenu,
    chosen: Option<&LootZone>,
    list: &mut ListPanel,
    lang: Language,
) {
    let tr = |ko, en| lang.text(ko, en);
    list.empty = Some(
        tr(
            "정의한 영역이 없습니다. A로 추가",
            "No zones defined. Press A to add one.",
        )
        .into(),
    );
    list.whole_action('a', tr("추가", "Add"));
    if let Some(zone) = chosen {
        list.action('x', tr("삭제", "Remove"));
        if zone.enabled() {
            list.action('d', tr("비활성화", "Disable"));
        } else {
            list.action('e', tr("활성화", "Enable"));
        }
        if list.rows.len() > 1 {
            list.action('u', tr("우선순위 높이기", "Raise priority"));
            list.action('n', tr("우선순위 낮추기", "Lower priority"));
        }
        list.action('.', tr("편집", "Edit"));
        if zone
            .map()
            .map_or(true, |area| area == game.mission.world.active_zone())
        {
            list.action('m', tr("지도", "Map"));
        }
    }
    list.whole_action(
        'f',
        if menu.zone_view.all {
            tr("먼 영역 숨기기", "Hide distant zones")
        } else {
            tr("모든 영역 표시", "Show all zones")
        },
    );
    list.whole_action(
        'o',
        if menu.zone_view.hide_overlay {
            tr("영역 표시", "Show overlay")
        } else {
            tr("영역 숨기기", "Hide overlay")
        },
    );
    list.whole_action(
        'g',
        if menu.zone_view.grid {
            tr("격자 숨기기", "Hide submap grid")
        } else {
            tr("격자 표시", "Submap grid")
        },
    );
}

pub(super) fn editor(
    game: &Session,
    menu: &PanelMenu,
    zone: &LootZone,
    lang: Language,
) -> ListPanel {
    let tr = |ko, en| lang.text(ko, en);
    let mut list = ListPanel::new(
        ID,
        tr("무엇을 변경하시겠습니까?", "What do you want to change?"),
    );
    let edit_options = if matches!(zone.options(), ZoneOptions::Filter(_)) {
        tr("필터 변경", "Edit filter")
    } else {
        tr("설정 변경", "Edit options")
    };
    for (id, name) in [
        (1, tr("이름 변경", "Edit name")),
        (2, tr("유형 변경", "Edit type")),
        (3, edit_options),
        (4, tr("위치 변경", "Edit position")),
        (5, tr("영역 이동", "Move position")),
    ] {
        let mut row = PanelRow::new(id, [id.to_string(), name.to_owned()]);
        row.enabled = id != 3 || !matches!(zone.options(), ZoneOptions::None);
        row.detail = match id {
            2 => lang.kind_name(game, zone.kind()),
            3 => lang.zone_options(game, zone).unwrap_or_else(|| {
                tr("이 종류에는 옵션이 없습니다.", "This zone has no options.").into()
            }),
            4 => tr("두 모서리를 선택합니다.", "Select two corners.").into(),
            5 => tr(
                "크기를 유지하며 왼쪽 위 모서리를 옮깁니다.",
                "Move the upper left corner and keep the size.",
            )
            .into(),
            _ => lang.zone_title(game, zone),
        };
        if row.enabled && menu.row.unwrap_or(1) == id {
            list.action('.', tr("선택", "Select"));
            if id == 3 && matches!(zone.options(), ZoneOptions::Blueprint { .. }) {
                list.action('l', tr("모양", "Layout"));
            }
        }
        list.rows.push(row);
    }
    overlays(game, menu, Some(zone), &mut list);
    list
}

pub(super) fn overlays(
    game: &Session,
    menu: &PanelMenu,
    chosen: Option<&LootZone>,
    list: &mut ListPanel,
) {
    if !menu.zone_view.hide_overlay {
        if let Some(zone) = chosen {
            list.marks = marks(game, zone);
        }
    }
    if !menu.zone_view.grid {
        return;
    }
    let world = &game.mission.world;
    let map = world.map();
    let Some(origin) = world.zone_square(Point { x: 0, y: 0 }) else {
        return;
    };
    // A BN submap spans twelve squares. Draw a fine dotted grid in absolute
    // coordinates so shifting the loaded window never shifts the boundaries.
    let center = menu.cursor.map_or(world.player(), |cursor| cursor.at);
    let span = |at: u16, size: u16| at.saturating_sub(48)..at.saturating_add(49).min(size);
    for y in span(center.y, map.height()) {
        let across = (origin.at[1] + i32::from(y)).rem_euclid(12) == 0;
        for x in span(center.x, map.width()) {
            let down = (origin.at[0] + i32::from(x)).rem_euclid(12) == 0;
            if across || down {
                list.marks.push(Mark {
                    at: Point { x, y },
                    shape: Shape::Dot {
                        size: if across && down { 4 } else { 2 },
                    },
                    tone: Tone::Muted,
                    glyph: None,
                });
            }
        }
    }
}
