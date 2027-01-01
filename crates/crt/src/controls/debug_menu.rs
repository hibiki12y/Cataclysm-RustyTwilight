//! Hidden sandbox & mapgen testing menu unlocked by shouting
//! [`crt_core::DEBUG_UNLOCK_PHRASE`] via `C -> b`.

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Direction, Named, Point, DEBUG_REVEAL_RADIUS};

use crate::{
    controls::{
        panels::{Deed, PanelDef, Step},
        PanelMenu, Session,
    },
    messages::Message,
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

pub(in crate::controls) const PANEL: PanelDef = PanelDef {
    id: "debug_menu",
    key: None,
    label: ("디버그 메뉴", "Debug menu"),
    available: |game| {
        game.mission.world.debug_menu_unlocked()
            && !game.mission.phase.finished()
            && game.mission.world.hp() > 0
    },
    open: |_| Step::Free,
    content,
    choose,
};

// Page keys
const PAGE_MAP: u64 = 1;
const PAGE_SPAWN: u64 = 2;
const PAGE_PLAYER: u64 = 3;
const PAGE_TIME: u64 = 4;
const PAGE_OMT_SEARCH: u64 = 5;
const PAGE_INSPECT: u64 = 6;
const PAGE_VEHICLES: u64 = 7;
const PAGE_ITEMS: u64 = 8;
const PAGE_MONSTERS_HOSTILE: u64 = 9;
const PAGE_MONSTERS_FRIENDLY: u64 = 10;
const PAGE_WEATHER: u64 = 11;

// Row ids (1..=99)
const ROW_CAT_MAP: u64 = 1;
const ROW_CAT_SPAWN: u64 = 2;
const ROW_CAT_PLAYER: u64 = 3;
const ROW_CAT_TIME: u64 = 4;

const ROW_MAP_REVEAL_Z: u64 = 10;
const ROW_MAP_REVEAL_ALL: u64 = 11;
const ROW_MAP_SEARCH: u64 = 12;
const ROW_MAP_COORDS: u64 = 13;
const ROW_MAP_LOCAL: u64 = 14;
const ROW_MAP_UP: u64 = 15;
const ROW_MAP_DOWN: u64 = 16;
const ROW_MAP_INSPECT: u64 = 17;

const ROW_SPAWN_VEHICLE: u64 = 20;
const ROW_SPAWN_ITEM: u64 = 21;
const ROW_SPAWN_MONSTER_H: u64 = 22;
const ROW_SPAWN_MONSTER_F: u64 = 23;
const ROW_SPAWN_CLEAR: u64 = 24;

const ROW_PLAYER_CLAIRVOYANCE: u64 = 30;
const ROW_PLAYER_GOD: u64 = 31;
const ROW_PLAYER_HEAL: u64 = 32;
const ROW_PLAYER_SKILLS: u64 = 33;

const ROW_TIME_1H: u64 = 40;
const ROW_TIME_6H: u64 = 41;
const ROW_TIME_NOON: u64 = 42;
const ROW_TIME_MIDNIGHT: u64 = 43;
const ROW_TIME_WEATHER: u64 = 44;

const FIELD_COORDS: &str = "debug-coords";

// High-bit namespaces so `choose` decodes selections purely from `row: u64`
// during deterministic replays without needing any cached menu state.
const TAG_SHIFT: u32 = 60;
const TAG_OMT: u64 = 1 << TAG_SHIFT;
const TAG_VEHICLE: u64 = 2 << TAG_SHIFT;
const TAG_ITEM: u64 = 3 << TAG_SHIFT;
const TAG_MON_H: u64 = 4 << TAG_SHIFT;
const TAG_MON_F: u64 = 5 << TAG_SHIFT;
const TAG_WEATHER: u64 = 6 << TAG_SHIFT;
const TAG_MASK: u64 = 0xF << TAG_SHIFT;
const PAYLOAD_MASK: u64 = (1 << TAG_SHIFT) - 1;

fn encode_omt([x, y, z]: [i32; 3]) -> u64 {
    let px = (i64::from(x) + (1i64 << 25)) as u64 & ((1 << 26) - 1);
    let py = (i64::from(y) + (1i64 << 25)) as u64 & ((1 << 26) - 1);
    let pz = (i64::from(z) + 32) as u64 & 0x3F;
    TAG_OMT | (px << 32) | (py << 6) | pz
}

fn decode_omt(row: u64) -> Result<[i32; 3]> {
    ensure!(row & TAG_MASK == TAG_OMT, "invalid OMT row");
    let px = ((row >> 32) & ((1 << 26) - 1)) as i64 - (1i64 << 25);
    let py = ((row >> 6) & ((1 << 26) - 1)) as i64 - (1i64 << 25);
    let pz = (row & 0x3F) as i64 - 32;
    let z = i32::try_from(pz).context("invalid Z")?;
    ensure!(
        (-10..=10).contains(&z),
        "Z-level must be between -10 and 10"
    );
    Ok([px as i32, py as i32, z])
}

fn parse_coords(text: &str, current_z: i8) -> Result<[i32; 3]> {
    let parts: Vec<&str> = text
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .collect();
    ensure!(
        parts.len() == 2 || parts.len() == 3,
        "enter x, y or x, y, z"
    );
    let x: i32 = parts[0].parse().context("invalid x")?;
    let y: i32 = parts[1].parse().context("invalid y")?;
    let z: i32 = match parts.get(2) {
        Some(s) => s.parse().context("invalid z")?,
        None => i32::from(current_z),
    };
    ensure!(
        (-10..=10).contains(&z),
        "Z-level must be between -10 and 10"
    );
    ensure!(
        x.unsigned_abs() <= 10_000_000 && y.unsigned_abs() <= 10_000_000,
        "coordinates out of range"
    );
    Ok([x, y, z])
}

fn add_row(list: &mut ListPanel, id: u64, key: char, label: impl Into<String>) {
    let mut row = PanelRow::new(id, [label]);
    row.shortcut = Some(key);
    list.rows.push(row);
}

fn content(game: &Session, menu: &PanelMenu, lang: Language) -> ListPanel {
    let tr = |ko, en| lang.text(ko, en);
    let world = &game.mission.world;
    let data = world.map().catalog();
    let page = menu.pages.last().map(|p| p.key);
    let mut list = match page {
        None => {
            let mut l = ListPanel::new(PANEL.id, tr("디버그 메뉴", "Debug Menu"));
            add_row(
                &mut l,
                ROW_CAT_MAP,
                'm',
                tr("맵 · 오버맵 테스트", "Map & Overmap"),
            );
            add_row(&mut l, ROW_CAT_SPAWN, 'c', tr("스폰", "Spawning"));
            add_row(
                &mut l,
                ROW_CAT_PLAYER,
                'a',
                tr("플레이어 보조", "Player & Cheats"),
            );
            add_row(
                &mut l,
                ROW_CAT_TIME,
                't',
                tr("시간 · 날씨", "Time & Weather"),
            );
            l
        }
        Some(PAGE_MAP) => {
            let mut l = ListPanel::new(PANEL.id, tr("맵 · 오버맵 테스트", "Map & Overmap"));
            add_row(
                &mut l,
                ROW_MAP_REVEAL_Z,
                'a',
                tr("오버맵 전체 공개 (현재 층)", "Reveal overmap (current Z)"),
            );
            add_row(
                &mut l,
                ROW_MAP_REVEAL_ALL,
                'b',
                tr(
                    "오버맵 전체 공개 (전 층 -10..=10)",
                    "Reveal overmap (all Z -10..=10)",
                ),
            );
            add_row(
                &mut l,
                ROW_MAP_SEARCH,
                'c',
                tr(
                    "오버맵 지형·스페셜 검색 순간이동",
                    "Search & teleport to OMT site",
                ),
            );
            add_row(
                &mut l,
                ROW_MAP_COORDS,
                'd',
                tr(
                    "오버맵 좌표 순간이동 (x, y, z)",
                    "Teleport to OMT coords (x, y, z)",
                ),
            );
            add_row(
                &mut l,
                ROW_MAP_LOCAL,
                'e',
                tr("근거리 타일 순간이동", "Local tile teleport"),
            );
            add_row(
                &mut l,
                ROW_MAP_UP,
                'u',
                tr("위층 이동 (Z+1)", "Step up (Z+1)"),
            );
            add_row(
                &mut l,
                ROW_MAP_DOWN,
                'f',
                tr("아래층 이동 (Z-1)", "Step down (Z-1)"),
            );
            add_row(
                &mut l,
                ROW_MAP_INSPECT,
                'i',
                tr("현재 구역 맵젠 진단", "Current mapgen inspector"),
            );
            l
        }
        Some(PAGE_OMT_SEARCH) => {
            let mut l = ListPanel::new(
                PANEL.id,
                tr(
                    "오버맵 지형·스페셜 검색 (/ 필터)",
                    "Overmap Sites (/ filter)",
                ),
            );
            for site in game.mission.debug_overmap_sites(DEBUG_REVEAL_RADIUS) {
                let loc_name = lang.named(data, Named::OvermapTerrain, &site.base_id);
                let label = format!(
                    "{loc_name}  [{}]  ({},{},{})  d={}",
                    site.raw_id, site.at[0], site.at[1], site.at[2], site.distance
                );
                let mut row = PanelRow::new(encode_omt(site.at), [label]);
                row.terms.push(site.raw_id);
                row.terms.push(site.base_id);
                l.rows.push(row);
            }
            if l.rows.is_empty() {
                let mut empty = PanelRow::new(
                    u64::MAX,
                    [tr(
                        "표시할 오버맵 지형이 없습니다 (시나리오 월드 전용)",
                        "No generated overmap sites (scenario worlds only)",
                    )],
                );
                empty.enabled = false;
                l.rows.push(empty);
            }
            l
        }
        Some(PAGE_INSPECT) => {
            let info = game.mission.debug_mapgen_info();
            let mut l = ListPanel::new(PANEL.id, tr("현재 구역 맵젠 진단", "Mapgen Inspector"));
            let lines = [
                format!("zone_id: {}", info.zone_id),
                format!("omt_id: {} (rot={})", info.omt_id, info.rotation_turns),
                format!(
                    "omt_coords: ({}, {}, {})",
                    info.omt_coords[0], info.omt_coords[1], info.omt_coords[2]
                ),
                format!("mapgen: {}", info.mapgen_source),
                format!(
                    "seed: {}",
                    info.seed.map_or_else(|| "none".into(), |s| s.to_string())
                ),
                format!("wave: {}", info.wave.unwrap_or_else(|| "none".into())),
                format!(
                    "monsters: {} (hostile={}, neutral={}, friendly={})",
                    info.monster_count,
                    info.hostile_count,
                    info.monster_count
                        .saturating_sub(info.hostile_count + info.friendly_count),
                    info.friendly_count
                ),
                format!("items: {}", info.item_count),
                format!(
                    "light: {}  rad: {}  temp: {}  {}: {}",
                    info.light,
                    info.radiation,
                    info.temperature_c
                        .map_or_else(|| "?".into(), |t| format!("{t:.1}C")),
                    if info.omt_coords[2] < 0 {
                        "surface_weather"
                    } else {
                        "weather"
                    },
                    info.weather_id.unwrap_or_else(|| "none".into())
                ),
                format!(
                    "vehicles: {}",
                    if info.vehicle_prototypes.is_empty() {
                        "none".into()
                    } else {
                        info.vehicle_prototypes
                            .iter()
                            .map(|(k, n)| format!("{k}×{n}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                ),
            ];
            for (idx, line) in lines.into_iter().enumerate() {
                let mut row = PanelRow::new(idx as u64 + 1, [line]);
                row.enabled = false;
                l.rows.push(row);
            }
            l
        }
        Some(PAGE_SPAWN) => {
            let mut l = ListPanel::new(PANEL.id, tr("스폰", "Spawning"));
            add_row(
                &mut l,
                ROW_SPAWN_VEHICLE,
                'v',
                tr("차량·함선 생성", "Spawn vehicle / ship"),
            );
            add_row(
                &mut l,
                ROW_SPAWN_ITEM,
                'i',
                tr("아이템 생성", "Wish for item"),
            );
            add_row(
                &mut l,
                ROW_SPAWN_MONSTER_H,
                'h',
                tr(
                    "몬스터 생성 (기본 성향)",
                    "Spawn monster (default attitude)",
                ),
            );
            add_row(
                &mut l,
                ROW_SPAWN_MONSTER_F,
                'f',
                tr("몬스터 생성 (우호적)", "Spawn monster (friendly)"),
            );
            add_row(
                &mut l,
                ROW_SPAWN_CLEAR,
                'x',
                tr("주변 적 몬스터 제거", "Clear hostile monsters"),
            );
            l
        }
        Some(PAGE_VEHICLES) => {
            let mut l = ListPanel::new(
                PANEL.id,
                tr("차량·함선 생성 (/ 필터)", "Spawn Vehicle (/ filter)"),
            );
            for (idx, id) in game.mission.debug_vehicle_ids().into_iter().enumerate() {
                let mut row = PanelRow::new(TAG_VEHICLE | (idx as u64 + 1), [id.clone()]);
                row.terms.push(id);
                l.rows.push(row);
            }
            l
        }
        Some(PAGE_ITEMS) => {
            let mut l =
                ListPanel::new(PANEL.id, tr("아이템 생성 (/ 필터)", "Wish Item (/ filter)"));
            for (idx, id) in game.mission.debug_item_ids().into_iter().enumerate() {
                let name = lang.item_name_by_id(data, &id);
                let label = format!("{name}  [{id}]");
                let mut row = PanelRow::new(TAG_ITEM | (idx as u64 + 1), [label]);
                row.terms.push(name.to_owned());
                if let Some(def) = data.item_definition(&id) {
                    if def.name != name {
                        row.terms.push(def.name.clone());
                    }
                }
                row.terms.push(id);
                l.rows.push(row);
            }
            l
        }
        Some(PAGE_MONSTERS_HOSTILE) | Some(PAGE_MONSTERS_FRIENDLY) => {
            let friendly = page == Some(PAGE_MONSTERS_FRIENDLY);
            let tag = if friendly { TAG_MON_F } else { TAG_MON_H };
            let title = if friendly {
                tr(
                    "몬스터 생성 - 우호적 (/ 필터)",
                    "Spawn Friendly Monster (/ filter)",
                )
            } else {
                tr(
                    "몬스터 생성 - 기본 성향 (/ 필터)",
                    "Spawn Monster - Default Attitude (/ filter)",
                )
            };
            let mut l = ListPanel::new(PANEL.id, title);
            for (idx, id) in game.mission.debug_monster_ids().into_iter().enumerate() {
                let name = lang.monster_name_by_id(data, &id);
                let label = format!("{name}  [{id}]");
                let mut row = PanelRow::new(tag | (idx as u64 + 1), [label]);
                row.terms.push(name.to_owned());
                if let Some(def) = data.monster_definition(&id) {
                    if def.name != name {
                        row.terms.push(def.name.clone());
                    }
                }
                row.terms.push(id);
                l.rows.push(row);
            }
            l
        }
        Some(PAGE_PLAYER) => {
            let mut l = ListPanel::new(PANEL.id, tr("플레이어 보조", "Player & Cheats"));
            let cv = if world.debug_clairvoyance() {
                tr("켜짐", "ON")
            } else {
                tr("꺼짐", "OFF")
            };
            let gm = if world.debug_god_mode() {
                tr("켜짐", "ON")
            } else {
                tr("꺼짐", "OFF")
            };
            add_row(
                &mut l,
                ROW_PLAYER_CLAIRVOYANCE,
                'v',
                format!(
                    "{} [{cv}]",
                    tr(
                        "전맵 투시·야간시야 토글",
                        "Toggle clairvoyance & night vision"
                    )
                ),
            );
            add_row(
                &mut l,
                ROW_PLAYER_GOD,
                'g',
                format!("{} [{gm}]", tr("무적 모드 토글", "Toggle god mode")),
            );
            add_row(
                &mut l,
                ROW_PLAYER_HEAL,
                'h',
                tr("완전 회복·욕구 초기화", "Full heal & reset needs"),
            );
            add_row(
                &mut l,
                ROW_PLAYER_SKILLS,
                'l',
                tr("모든 기술 숙련·제작법 해금", "Max skills & unlock recipes"),
            );
            l
        }
        Some(PAGE_TIME) => {
            let mut l = ListPanel::new(PANEL.id, tr("시간 · 날씨", "Time & Weather"));
            add_row(&mut l, ROW_TIME_1H, 'a', tr("+1시간", "+1 hour"));
            add_row(&mut l, ROW_TIME_6H, 'b', tr("+6시간", "+6 hours"));
            add_row(
                &mut l,
                ROW_TIME_NOON,
                'n',
                tr("정오 12:00", "Set noon 12:00"),
            );
            add_row(
                &mut l,
                ROW_TIME_MIDNIGHT,
                'd',
                tr("자정 00:00", "Set midnight 00:00"),
            );
            add_row(
                &mut l,
                ROW_TIME_WEATHER,
                'c',
                tr("날씨 선택", "Set weather"),
            );
            l
        }
        Some(PAGE_WEATHER) => {
            let mut l =
                ListPanel::new(PANEL.id, tr("날씨 선택 (/ 필터)", "Set Weather (/ filter)"));
            for (idx, id) in game.mission.debug_weather_ids().into_iter().enumerate() {
                let mut row = PanelRow::new(TAG_WEATHER | (idx as u64 + 1), [id.clone()]);
                row.terms.push(id);
                l.rows.push(row);
            }
            l
        }
        Some(_) => ListPanel::new(PANEL.id, tr("디버그 메뉴", "Debug Menu")),
    };
    list.action('.', tr("선택", "Select"));
    list
}

fn omt_teleport_notice(
    game: &Session,
    requested: [i32; 3],
    landing: Point,
    coords: bool,
) -> Message {
    let actual = game.mission.debug_mapgen_info().omt_coords;
    if actual != requested {
        return Message::new(
            Tone::Warn,
            &format!(
                "({},{},{})에 착지 불가 → 오버맵 ({},{},{}) ({},{}) 이동 완료",
                requested[0],
                requested[1],
                requested[2],
                actual[0],
                actual[1],
                actual[2],
                landing.x,
                landing.y
            ),
            &format!(
                "No landing at ({},{},{}); teleported to OMT ({},{},{}) -> ({},{})",
                requested[0],
                requested[1],
                requested[2],
                actual[0],
                actual[1],
                actual[2],
                landing.x,
                landing.y
            ),
        );
    }
    if coords {
        Message::new(
            Tone::Good,
            &format!(
                "좌표 ({},{},{}) → ({},{}) 이동 완료",
                requested[0], requested[1], requested[2], landing.x, landing.y
            ),
            &format!(
                "Teleported to ({},{},{}) -> ({},{})",
                requested[0], requested[1], requested[2], landing.x, landing.y
            ),
        )
    } else {
        Message::new(
            Tone::Good,
            &format!(
                "오버맵 ({},{},{}) → ({},{}) 이동 완료",
                requested[0], requested[1], requested[2], landing.x, landing.y
            ),
            &format!(
                "Teleported to OMT ({},{},{}) -> ({},{})",
                requested[0], requested[1], requested[2], landing.x, landing.y
            ),
        )
    }
}

fn step_z_notice(game: &Session, dz: i32, requested: [i32; 3], landing: Point) -> Message {
    if game.mission.debug_mapgen_info().omt_coords != requested {
        return omt_teleport_notice(game, requested, landing, false);
    }
    let z = game.mission.world.elevation();
    if dz >= 0 {
        Message::new(
            Tone::Good,
            &format!("위층 이동: Z{z:+} ({},{})", landing.x, landing.y),
            &format!("Moved up to Z{z:+} ({},{})", landing.x, landing.y),
        )
    } else {
        Message::new(
            Tone::Good,
            &format!("아래층 이동: Z{z:+} ({},{})", landing.x, landing.y),
            &format!("Moved down to Z{z:+} ({},{})", landing.x, landing.y),
        )
    }
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    ensure!(
        game.mission.world.debug_menu_unlocked(),
        "debug menu is locked"
    );
    match deed {
        Deed::Act('.') => match row & TAG_MASK {
            TAG_OMT => {
                let at = decode_omt(row)?;
                let landing = game.mission.debug_teleport_omt(at)?;
                game.tell(omt_teleport_notice(game, at, landing, false));
                Ok(Step::Changed)
            }
            TAG_VEHICLE => {
                let idx = ((row & PAYLOAD_MASK) as usize)
                    .checked_sub(1)
                    .context("invalid vehicle row")?;
                let id = game
                    .mission
                    .debug_vehicle_ids()
                    .into_iter()
                    .nth(idx)
                    .context("unknown vehicle")?;
                let vid = game.mission.debug_spawn_vehicle(&id, Direction::North)?;
                game.tell(Message::new(
                    Tone::Good,
                    &format!("차량 생성: {id} (#{vid})"),
                    &format!("Spawned vehicle: {id} (#{vid})"),
                ));
                Ok(Step::Changed)
            }
            TAG_ITEM => {
                let idx = ((row & PAYLOAD_MASK) as usize)
                    .checked_sub(1)
                    .context("invalid item row")?;
                let id = game
                    .mission
                    .debug_item_ids()
                    .into_iter()
                    .nth(idx)
                    .context("unknown item")?;
                let at = game.mission.world.debug_wish_item(&id)?;
                game.tell(Message::new(
                    Tone::Good,
                    &format!("아이템 생성: {id} ({},{})", at.x, at.y),
                    &format!("Spawned item: {id} ({},{})", at.x, at.y),
                ));
                Ok(Step::Changed)
            }
            TAG_MON_H | TAG_MON_F => {
                let friendly = row & TAG_MASK == TAG_MON_F;
                let idx = ((row & PAYLOAD_MASK) as usize)
                    .checked_sub(1)
                    .context("invalid monster row")?;
                let id = game
                    .mission
                    .debug_monster_ids()
                    .into_iter()
                    .nth(idx)
                    .context("unknown monster")?;
                let at = game.mission.world.debug_spawn_monster(&id, friendly)?;
                let attitude = game
                    .mission
                    .world
                    .monsters()
                    .iter()
                    .find(|m| m.position == at)
                    .map(|m| m.attitude(game.mission.world.player()));
                let (ko, en) = match attitude {
                    Some(crt_core::MonsterAttitude::Friend) => ("우호", "friendly"),
                    Some(crt_core::MonsterAttitude::Attack) => ("적대", "hostile"),
                    Some(
                        crt_core::MonsterAttitude::Follow
                        | crt_core::MonsterAttitude::Flee
                        | crt_core::MonsterAttitude::Ignore,
                    )
                    | None => ("중립", "neutral"),
                };
                game.tell(Message::new(
                    Tone::Good,
                    &format!("몬스터 생성 ({ko}): {id} ({},{})", at.x, at.y),
                    &format!("Spawned {en} monster: {id} ({},{})", at.x, at.y),
                ));
                Ok(Step::Changed)
            }
            TAG_WEATHER => {
                let idx = ((row & PAYLOAD_MASK) as usize)
                    .checked_sub(1)
                    .context("invalid weather row")?;
                let id = game
                    .mission
                    .debug_weather_ids()
                    .into_iter()
                    .nth(idx)
                    .context("unknown weather")?;
                game.mission.world.debug_set_weather(&id)?;
                game.tell(Message::new(
                    Tone::Good,
                    &format!("날씨 변경: {id}"),
                    &format!("Weather set: {id}"),
                ));
                Ok(Step::Changed)
            }
            0 => choose_fixed(game, row),
            _ => bail!("invalid debug row"),
        },
        Deed::Text { field, text } if field == FIELD_COORDS => {
            let z = game.mission.world.elevation();
            let at = parse_coords(text, z)?;
            let landing = game.mission.debug_teleport_omt(at)?;
            game.tell(omt_teleport_notice(game, at, landing, true));
            Ok(Step::Changed)
        }
        Deed::Square(target) if row == ROW_MAP_LOCAL => {
            game.mission.debug_teleport_local(*target)?;
            game.tell(Message::new(
                Tone::Good,
                &format!("로컬 이동: ({}, {})", target.x, target.y),
                &format!("Teleported to ({}, {})", target.x, target.y),
            ));
            Ok(Step::Changed)
        }
        _ => bail!("invalid debug action"),
    }
}

fn choose_fixed(game: &mut Session, row: u64) -> Result<Step> {
    match row {
        ROW_CAT_MAP => Ok(Step::Page(PAGE_MAP)),
        ROW_CAT_SPAWN => Ok(Step::Page(PAGE_SPAWN)),
        ROW_CAT_PLAYER => Ok(Step::Page(PAGE_PLAYER)),
        ROW_CAT_TIME => Ok(Step::Page(PAGE_TIME)),
        ROW_MAP_REVEAL_Z => {
            game.mission.debug_reveal_overmap(false)?;
            game.tell(Message::new(
                Tone::Good,
                "현재 층 오버맵 전체 공개 완료.",
                "Revealed overmap on current Z-level.",
            ));
            Ok(Step::Changed)
        }
        ROW_MAP_REVEAL_ALL => {
            game.mission.debug_reveal_overmap(true)?;
            game.tell(Message::new(
                Tone::Good,
                "전 층(-10..=10) 오버맵 전체 공개 완료.",
                "Revealed overmap across all Z-levels (-10..=10).",
            ));
            Ok(Step::Changed)
        }
        ROW_MAP_SEARCH => Ok(Step::Page(PAGE_OMT_SEARCH)),
        ROW_MAP_COORDS => {
            let [x, y] = game.mission.world.atlas_position();
            let z = game.mission.world.elevation();
            Ok(Step::Text {
                field: FIELD_COORDS,
                label: ("좌표 입력 (x, y 또는 x, y, z)", "Enter x, y or x, y, z"),
                text: format!("{x}, {y}, {z}"),
                limit: 64,
            })
        }
        ROW_MAP_LOCAL => Ok(Step::Square {
            from: game.mission.world.player(),
        }),
        ROW_MAP_UP => {
            let before = game.mission.debug_mapgen_info().omt_coords;
            let requested = [before[0], before[1], before[2] + 1];
            let landing = game.mission.debug_step_z(1)?;
            game.tell(step_z_notice(game, 1, requested, landing));
            Ok(Step::Changed)
        }
        ROW_MAP_DOWN => {
            let before = game.mission.debug_mapgen_info().omt_coords;
            let requested = [before[0], before[1], before[2] - 1];
            let landing = game.mission.debug_step_z(-1)?;
            game.tell(step_z_notice(game, -1, requested, landing));
            Ok(Step::Changed)
        }
        ROW_MAP_INSPECT => Ok(Step::Page(PAGE_INSPECT)),
        ROW_SPAWN_VEHICLE => Ok(Step::Page(PAGE_VEHICLES)),
        ROW_SPAWN_ITEM => Ok(Step::Page(PAGE_ITEMS)),
        ROW_SPAWN_MONSTER_H => Ok(Step::Page(PAGE_MONSTERS_HOSTILE)),
        ROW_SPAWN_MONSTER_F => Ok(Step::Page(PAGE_MONSTERS_FRIENDLY)),
        ROW_SPAWN_CLEAR => {
            let count = game.mission.world.debug_clear_area_monsters()?;
            game.tell(Message::new(
                Tone::Good,
                &format!("주변 적 몬스터 {count}마리 제거."),
                &format!("Cleared {count} hostile monsters."),
            ));
            Ok(Step::Changed)
        }
        ROW_PLAYER_CLAIRVOYANCE => {
            let on = game.mission.world.debug_toggle_clairvoyance()?;
            game.tell(Message::new(
                Tone::Good,
                if on {
                    "전맵 투시·야간시야 켜짐."
                } else {
                    "전맵 투시·야간시야 꺼짐."
                },
                if on {
                    "Clairvoyance & night vision ON."
                } else {
                    "Clairvoyance & night vision OFF."
                },
            ));
            Ok(Step::Changed)
        }
        ROW_PLAYER_GOD => {
            let on = game.mission.world.debug_toggle_god_mode()?;
            game.tell(Message::new(
                Tone::Good,
                if on {
                    "무적 모드 켜짐."
                } else {
                    "무적 모드 꺼짐."
                },
                if on { "God mode ON." } else { "God mode OFF." },
            ));
            Ok(Step::Changed)
        }
        ROW_PLAYER_HEAL => {
            game.mission.world.debug_full_heal()?;
            game.tell(Message::new(
                Tone::Good,
                "완전 회복 및 욕구 초기화 완료.",
                "Fully healed and reset needs.",
            ));
            Ok(Step::Changed)
        }
        ROW_PLAYER_SKILLS => {
            let count = game.mission.world.debug_boost_skills_and_recipes()?;
            game.tell(Message::new(
                Tone::Good,
                &format!("기술 {count}개 최대 숙련 및 모든 제작법 해금."),
                &format!("Maxed {count} skills and unlocked all recipes."),
            ));
            Ok(Step::Changed)
        }
        ROW_TIME_1H => {
            game.mission.world.debug_advance_seconds(3600)?;
            game.tell(Message::new(
                Tone::Good,
                "시간 +1시간 진행.",
                "Advanced time by +1 hour.",
            ));
            Ok(Step::Changed)
        }
        ROW_TIME_6H => {
            game.mission.world.debug_advance_seconds(6 * 3600)?;
            game.tell(Message::new(
                Tone::Good,
                "시간 +6시간 진행.",
                "Advanced time by +6 hours.",
            ));
            Ok(Step::Changed)
        }
        ROW_TIME_NOON => {
            let delta = game.mission.world.debug_set_time_of_day(12, 0)?;
            game.tell(Message::new(
                Tone::Good,
                &format!("정오 12:00 설정 (+{delta}초)."),
                &format!("Set time to noon 12:00 (+{delta}s)."),
            ));
            Ok(Step::Changed)
        }
        ROW_TIME_MIDNIGHT => {
            let delta = game.mission.world.debug_set_time_of_day(0, 0)?;
            game.tell(Message::new(
                Tone::Good,
                &format!("자정 00:00 설정 (+{delta}초)."),
                &format!("Set time to midnight 00:00 (+{delta}s)."),
            ));
            Ok(Step::Changed)
        }
        ROW_TIME_WEATHER => Ok(Step::Page(PAGE_WEATHER)),
        _ => bail!("unknown debug menu row {row}"),
    }
}

#[cfg(test)]
mod tests;
