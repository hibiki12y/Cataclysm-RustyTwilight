//! Paused physical item selection. Use the same rows as the controller so the
//! highlighted id stays authoritative when the view is filtered or resized.

use crt_core::{Outcome, MOVES_PER_TURN};
use unicode_width::UnicodeWidthStr;

use super::{fit_name, grams, seconds, View, AMBER, DANGER, DIM, MINT, PALE, RUST, WATER};
use crate::controls::{Mode, Session, Sort};
use crate::mission::Mission;

impl View {
    /// Show the liquid separately from the container's external dimensions.
    fn liquid_label(&self, game: &Mission, id: u64) -> Option<String> {
        let world = &game.world;
        let kind = world.instance(id)?.kind;
        let capacity = world.item_definition(kind)?.container.as_ref()?.capacity_ml;
        let Some(stack) = world.contents(id) else {
            return Some(format!(
                "{}   0/{capacity}ml",
                self.language.text("비어 있음", "Empty")
            ));
        };
        let volume = world.item_definition(stack.kind)?.volume_for(stack.charges);
        let (_, name) = self.item(game, stack.kind);
        Some(format!(
            "#{} {} ×{}   {volume}/{capacity}ml",
            stack.id,
            fit_name(name, 14),
            stack.charges
        ))
    }

    pub(super) fn items(&self, session: &Session, cols: u16, rows: u16) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &session.mission.world;
        let menu = &session.menu;
        let nearby = session.mode == Mode::Nearby;
        let width = usize::from(cols.min(85) - 4);
        let line = |text: &str| format!("  {}", fit_name(text, width));
        let rule = self.paint(DIM, line(&"─".repeat(width)));
        let items = menu.rows(world, session.mode);
        let index = menu.index(&items);
        let selected = index.map(|i| items[i]);
        let title = if menu.pour_from.is_some() {
            tr("받을 용기", "POUR INTO")
        } else if nearby {
            tr("주변 물건", "NEARBY")
        } else {
            tr("소지품", "CARRIED")
        };
        let here = world.player();
        let order = match menu.sort {
            Sort::Id => tr("번호", "ID"),
            Sort::Name => tr("이름", "Name"),
            Sort::Weight => tr("무게", "Weight"),
            Sort::Volume => tr("부피", "Volume"),
        };
        let load = world.load();
        let summary = if session.mission.survival {
            format!(
                "{} / {} g    {} / {} ml    {} {}",
                grams(load.weight_mg),
                load.capacity_mg / 1000,
                load.volume_ml,
                load.storage_ml,
                tr("속도", "Speed"),
                load.speed()
            )
        } else {
            format!("{} g    {} ml", grams(load.weight_mg), load.volume_ml)
        };
        let overloaded = load.weight_mg > load.capacity_mg;
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!(
                    "{title}   {}/{}    @ {},{}    {}",
                    index.map_or(0, |i| i + 1),
                    items.len(),
                    here.x,
                    here.y,
                    tr("일시 정지", "PAUSED")
                )),
            ),
            self.paint(if overloaded { DANGER } else { MINT }, line(&summary)),
            line(&format!(
                "T {}  {order}    / {}  {}{}",
                tr("정렬", "Sort"),
                tr("검색", "Filter"),
                menu.filter,
                if menu.editing { "_" } else { "" }
            )),
            rule.clone(),
        ];
        // Reserve one line for contents without changing pages as the cursor moves.
        let containers = menu.pour_from.is_some()
            || items.iter().any(|it| {
                world
                    .item_definition(it.kind)
                    .is_some_and(|def| def.container.is_some())
            });
        let page = usize::from(rows.saturating_sub(13 + u16::from(containers))).max(1);
        let start = index.unwrap_or(0) / page * page;
        for i in start..start + page {
            let Some(it) = items.get(i) else {
                lines.push(
                    if i == 0 && menu.pour_from.is_some() && menu.filter.is_empty() {
                        line(tr(
                            "가까이에 받을 용기가 없습니다.",
                            "No suitable container in reach.",
                        ))
                    } else if i == 0 {
                        line(tr("표시할 물건이 없습니다.", "No matching items."))
                    } else {
                        String::new()
                    },
                );
                continue;
            };
            let active = Some(i) == index;
            let marker = if active { '>' } else { ' ' };
            let location = if let Some(p) = it.position {
                format!("({},{})", p.x, p.y)
            } else if it.equipped {
                tr("장착", "Equipped").into()
            } else {
                tr("가방", "Bag").into()
            };
            let (weight, volume) = world.dimensions(*it);
            let (_, name) = self.item(&session.mission, it.kind);
            let prefix = format!("{marker} #{:<3} ", it.id);
            let detail = format!(
                " ×{}   {location}  {}g  {volume}ml",
                it.count,
                grams(weight)
            );
            let room = width.saturating_sub(prefix.width() + detail.width());
            let label = fit_name(name, room);
            let gap = " ".repeat(room.saturating_sub(label.width()));
            let color = if active {
                AMBER
            } else if it.equipped {
                MINT
            } else {
                PALE
            };
            lines.push(self.paint(color, line(&format!("{prefix}{label}{gap}{detail}"))));
        }
        lines.push(rule);
        let detail = if let Some(it) = selected {
            let count = menu.count.unwrap_or(it.count);
            let (action, cost) = if let Some(from) = menu.pour_from {
                let cost = match world.pour_preview(from, it.id) {
                    Outcome::Poured(_) => Ok(MOVES_PER_TURN),
                    reason => Err(reason),
                };
                (tr("따르기", "Pour"), cost)
            } else if nearby {
                let take = tr("줍기", "Take");
                match world.pickup_preview(it.id) {
                    Outcome::Wielded(_) => (tr("집어 들기", "Wield"), Ok(MOVES_PER_TURN)),
                    Outcome::Worn(_) => (tr("집어 입기", "Wear"), Ok(MOVES_PER_TURN)),
                    Outcome::PickedUp(_) => (take, Ok(MOVES_PER_TURN)),
                    reason => (take, Err(reason)),
                }
            } else {
                (tr("놓기", "Drop"), world.drop_cost(it.id, count))
            };
            let time = match cost {
                Ok(moves) => format!("{}s", seconds(u64::from(load.elapsed(moves)))),
                Err(Outcome::NeedsContainer) => tr("용기 필요", "Needs container").into(),
                Err(Outcome::CannotDrop) => tr("내려놓기 불가", "Cannot drop").into(),
                Err(Outcome::NoStorage) => tr("수납 불가", "No room").into(),
                Err(Outcome::TooHeavy) => tr("무게 초과", "Too heavy").into(),
                Err(Outcome::ContainerFull) => tr("용량 초과", "Container full").into(),
                Err(_) => tr("수량 오류", "Invalid count").into(),
            };
            format!(
                "{action} ×{count}  {time}   #{}  {}",
                it.id,
                world.item_id(it.kind)
            )
        } else if let Some(id) = menu.id {
            format!("#{id}   {}", tr("목록에 없는 번호", "ID outside this list"))
        } else {
            String::new()
        };
        lines.push(self.paint(WATER, line(&detail)));
        if containers {
            let mut contents = selected
                .and_then(|it| self.liquid_label(&session.mission, it.id))
                .unwrap_or_default();
            if menu.pour_from.is_none() && !menu.editing && !menu.aiming {
                if let Some(stack) = selected.and_then(|it| world.contents(it.id)) {
                    let ml = world
                        .item_definition(stack.kind)
                        .expect("liquid definition")
                        .volume_for(1);
                    contents.push_str(&format!("   F {} {ml}ml", tr("따르기", "pour")));
                } else if contents.is_empty()
                    && items.iter().any(|it| world.contents(it.id).is_some())
                {
                    contents = tr(
                        "액체가 든 용기를 선택하고 F로 따르기",
                        "Select a filled container and press F to pour.",
                    )
                    .into();
                }
            }
            lines.push(self.paint(MINT, line(&contents)));
        }
        let action = if menu.editing {
            tr(
                "BN ID·영문 이름 입력   Enter / . 검색",
                "Type BN id or name   Enter / . to filter",
            )
        } else if menu.pour_from.is_some() {
            tr(
                "Enter / . 따르기   W/S 선택   숫자 번호 입력",
                "Enter / . pour   W/S select   Type item ID",
            )
        } else if menu.aiming {
            tr(
                "놓을 방향을 선택하세요.  1~9 또는 방향키",
                "Drop where?  Numpad direction or arrows",
            )
        } else if nearby {
            tr(
                "Enter / . 줍기   W/S 선택   숫자 번호 입력",
                "Enter / . take   W/S select   Type item ID",
            )
        } else {
            match selected.map(|it| world.gear_change(it.id)) {
                Some(Outcome::NoStorage) => tr(
                    "Enter / . 놓기   D 방향 지정   E 수납 불가",
                    "Enter / . drop   D direction   E no room",
                ),
                Some(
                    Outcome::Worn(_)
                    | Outcome::Removed(_)
                    | Outcome::Wielded(_)
                    | Outcome::Stowed(_),
                ) => tr(
                    "Enter / . 놓기   D 방향 지정   E 장착·해제",
                    "Enter / . drop   D direction   E equip / stow",
                ),
                _ => tr(
                    "Enter / . 놓기   D 방향 지정",
                    "Enter / . drop   D direction",
                ),
            }
        };
        lines.push(self.paint(AMBER, line(action)));
        let source;
        let hint = if let Some(from) = menu.pour_from {
            let contents = self
                .liquid_label(&session.mission, from)
                .unwrap_or_default();
            source = format!("{} #{from}   {contents}", tr("출발 용기", "From"));
            &source
        } else if !nearby {
            tr(
                "W/S 선택   숫자 번호 입력   * 수량   +/- 조절",
                "W/S select   Type item ID   * count   +/- adjust",
            )
        } else if world.dangerous_pickups() {
            tr(
                "위험한 운반 허용  ·  무게 한도의 4배까지",
                "Dangerous pickups allowed up to 4× safe weight",
            )
        } else if world.manual_pickup() && session.mission.survival {
            tr(
                "수납 공간 부족 시 빈 장비 칸에 바로 장착",
                "If needed, equip directly into an empty slot",
            )
        } else {
            tr(
                "현재 칸과 인접한 8칸에서 줍습니다.",
                "Take items here or one square away.",
            )
        };
        lines.push(line(hint));
        lines.push(line(if menu.editing {
            tr(
                "Backspace 지우기    Esc 취소",
                "Backspace erase    Esc cancel",
            )
        } else {
            tr(
                "Esc 취소   P 저장   R 재시작   Q 종료",
                "Esc cancel   P save   R restart   Q quit",
            )
        }));
        lines
    }
}
