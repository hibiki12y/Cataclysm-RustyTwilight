//! Two inventories in their recorded order. Limit each client to the part
//! around its own cursor, even when a merchant has thousands of goods.
use super::{fold, nested_mark, CommunityMenu, Session, TradeRow, View, World};
use crate::{
    client::Command,
    controls::{CommunityInput, Mode},
    translate::strip_markup,
    view::{fit_name, fit_tail, panels, AMBER, DANGER, DIM, MINT, RUST, WATER},
};
use crt_core::{Described, Named};
use serde::Serialize;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct TradeSheet {
    title: String,
    credit: String,
    totals: Vec<String>,
    refusal: Option<String>,
    panes: [Pane; 2],
    category: bool,
    info: Option<Information>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Pane {
    title: String,
    active: bool,
    filter: String,
    total: usize,
    cursor: usize,
    rows: Vec<Good>,
    notes: Vec<String>,
    empty: &'static str,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Good {
    index: usize,
    name: String,
    group: String,
    marked: bool,
    price: u32,
    available: u16,
    chosen: u16,
    pick: Command,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Information {
    title: &'static str,
    lines: Vec<String>,
    page: u16,
}

impl View {
    fn trade_name(&self, world: &World, row: &TradeRow) -> String {
        let display = self.ware_name(world, row);
        let Some(id) = row.physical else {
            return display;
        };
        let mut name = self.own_name(world, id, &display).to_string();
        if world.weapon_instance() == Some(id) {
            name.push_str(self.language.text(" (손에 듦)", " (in hand)"));
        }
        name.push_str(&self.bottle_liquid_mark(world, id));
        name.push_str(&nested_mark(self.language, world, id));
        format!("{name} #{id}")
    }

    fn trade_information(&self, session: &Session, row: &TradeRow, page: u16) -> Information {
        let game = &session.mission;
        let world = &game.world;
        let lang = self.language;
        let data = world.map().catalog();
        let mut lines = vec![self.trade_name(world, row)];
        if let Some(item) = row
            .physical
            .and_then(|id| world.instance(id).or_else(|| world.cargo_item(id)))
        {
            let description = lang.item_description(game, world, item).unwrap_or_default();
            lines.extend(
                self.item_information(game, item, &description)
                    .into_iter()
                    .flatten(),
            );
        } else if let Some(def) = data.item_definition(&row.name) {
            let (id, name) = row.group(world);
            lines.push(lang.inventory_category_label(id, name).to_owned());
            let materials: Vec<_> = def
                .materials
                .iter()
                .map(|id| lang.named(data, Named::Material, id))
                .collect();
            if !materials.is_empty() {
                lines.push(format!(
                    "{} {}",
                    lang.text("재질:", "Material:"),
                    materials.join(", ")
                ));
            }
            if let Some((ml, mg)) = world.trade_pack_size(&row.name) {
                lines.push(format!(
                    "{} {:.3} L  {} {:.3} kg",
                    lang.text("부피:", "Volume:"),
                    ml as f64 / 1000.0,
                    lang.text("무게:", "Weight:"),
                    mg as f64 / 1_000_000.0
                ));
            }
            lines.extend(lang.catalog_description(data, Described::Item, &row.name));
        }
        Information {
            title: lang.text("물품 정보", "Item information"),
            lines: lines
                .iter()
                .flat_map(|s| s.lines())
                .map(|s| strip_markup(s).into_owned())
                .collect(),
            page,
        }
    }

    pub(crate) fn trade_sheet(&self, session: &Session) -> Option<TradeSheet> {
        let main = &session.community;
        let world = &session.mission.world;
        if session.mode != Mode::Community
            || !session.mission.scenario_world()
            || !main.drafting(world)
            || main.confirm
            || main.accost.is_some()
        {
            return None;
        }
        let npc = main.selected(world)?;
        let lang = self.language;
        let tr = |ko, en| lang.text(ko, en);
        let resident = lang.resident_name(world, &npc.name);
        let other = main.opposite();
        let (theirs, yours) = if main.input == CommunityInput::Buy {
            (main, &other)
        } else {
            (&other, main)
        };
        let draft = main.draft();
        let mut info = None;
        let mut pane = |menu: &CommunityMenu, owner: &str| {
            let goods = menu.goods(world, npc);
            let active = menu.input == main.input;
            let current = goods.get(menu.index);
            if active {
                info = main
                    .trade_info
                    .zip(current)
                    .map(|(page, row)| self.trade_information(session, row, page));
            }
            let group = current
                .filter(|_| active && main.trade_category)
                .map(|r| r.group(world).0);
            const WINDOW: usize = 64;
            let start = menu
                .index
                .saturating_sub(WINDOW / 2)
                .min(goods.len().saturating_sub(WINDOW));
            let rows = goods
                .iter()
                .enumerate()
                .skip(start)
                .take(WINDOW)
                .map(|(index, row)| {
                    let (id, label) = row.group(world);
                    Good {
                        index,
                        name: self.trade_name(world, row),
                        group: lang.inventory_category_label(id, label).to_owned(),
                        marked: group == Some(id),
                        price: row.price.unwrap_or_default(),
                        available: row.quantity,
                        chosen: draft.chosen(row),
                        pick: Command::Action {
                            id: row.pick(npc, menu.input),
                        },
                    }
                })
                .collect();
            let notes = if menu.input == CommunityInput::Buy {
                world
                    .restock_in(npc.id)
                    .map(|left| lang.next_delivery(left))
                    .into_iter()
                    .collect()
            } else {
                self.unsold(menu, world, npc.id, 52, 2)
            };
            Pane {
                title: format!("{} {owner}", tr("소지품:", "Inventory:")),
                active,
                filter: menu.trade_filter().to_owned(),
                total: goods.len(),
                cursor: menu.index,
                rows,
                notes,
                empty: if menu.trade_filter().is_empty() {
                    tr("거래할 물품이 없습니다.", "No eligible items.")
                } else {
                    tr("아무것도 찾지 못했습니다.", "Nothing found.")
                },
            }
        };
        let (totals, refusal) = self.trade_totals(session, npc);
        Some(TradeSheet {
            title: format!("{} {resident}", tr("거래 상대:", "Trading with")),
            credit: format!("{} {}¢", tr("잔액", "Credit"), npc.balance()),
            totals,
            refusal,
            panes: [pane(theirs, resident), pane(yours, tr("나", "You"))],
            category: main.trade_category,
            info,
        })
    }
}

impl Pane {
    fn column(&self, width: usize, space: usize) -> Vec<(u8, String)> {
        let mut lines = vec![(if self.active { AMBER } else { DIM }, self.title.clone())];
        if self.rows.is_empty() {
            lines.push((DIM, self.empty.into()));
        }
        let offset = self
            .cursor
            .saturating_sub(space / 2)
            .min(self.total.saturating_sub(space));
        for row in self.rows.iter().filter(|r| r.index >= offset).take(space) {
            let cursor = self.active && self.cursor == row.index;
            let marker = if cursor {
                '>'
            } else if row.marked {
                '*'
            } else {
                ' '
            };
            let tone = if cursor || row.marked {
                AMBER
            } else if row.chosen > 0 {
                MINT
            } else {
                WATER
            };
            let text = format!(
                "{marker} {} [{}] {}¢ ×{}  {}",
                row.index + 1,
                row.chosen,
                row.price,
                row.available,
                row.name
            );
            lines.push((tone, fit_name(&text, width)));
        }
        lines
    }
}

impl TradeSheet {
    pub(super) fn panel(
        &self,
        view: &View,
        session: &Session,
        cols: u16,
        rows: u16,
    ) -> Vec<String> {
        let lang = view.language;
        let tr = |ko, en| lang.text(ko, en);
        let width = usize::from(cols.saturating_sub(4));
        let height = usize::from(rows.saturating_sub(3));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let active = usize::from(self.panes[1].active);
        let focus = &self.panes[active];
        let mut lines = vec![view.paint(RUST, line(&format!("{}   {}", self.title, self.credit)))];
        lines.extend(self.totals.iter().map(|s| line(s)));
        let mut footer = Vec::new();
        let query = session.community.trade_query();
        if self.info.is_none() {
            for note in &focus.notes {
                lines.push(view.paint(DIM, line(note)));
            }
            if query.is_some() || !focus.filter.is_empty() {
                let tail = fit_tail(query.unwrap_or(&focus.filter), width.saturating_sub(10));
                let caret = if query.is_some() { "_" } else { "" };
                lines.push(view.paint(
                    WATER,
                    line(&format!("{}  {tail}{caret}", tr("필터", "Filter"))),
                ));
            }
            if let Some(row) = focus.rows.iter().find(|r| r.index == focus.cursor) {
                footer.push(view.paint(AMBER, line(&format!("{} · {}", row.name, row.group))));
            }
            if let Some(text) = &self.refusal {
                footer.extend(
                    fold(text, width)
                        .iter()
                        .map(|s| view.paint(DANGER, line(s))),
                );
            }
            if query.is_some() {
                footer.push(line(tr(
                    "이름·ID  c:분류  m:재료  q:기능  -제외",
                    "Name/id  c:category  m:material  q:quality  -omit",
                )));
                footer.push(line(tr(
                    "Enter 적용   Esc 취소",
                    "Enter apply   Esc cancel",
                )));
            } else {
                footer.push(line(if self.category {
                    tr(
                        "[=] 자동 정산  [;] 분류 선택 [켜짐]",
                        "[=] autobalance  [;] category select [ON]",
                    )
                } else {
                    tr(
                        "[e] 정보  [=] 자동 정산  [;] 분류 선택 [꺼짐]",
                        "[e] examine  [=] balance  [;] category select [OFF]",
                    )
                }));
                footer.push(line(if self.category {
                    tr(
                        "Tab 전환  ↑/↓ 분류  → 전부  ← 해제",
                        "Tab switch  ↑/↓ category  → all  ← deselect",
                    )
                } else {
                    tr(
                        "Tab 구매/판매  숫자+→ 수량  → 전부  ← 해제",
                        "Tab switch  0-9 + → count  → all  ← deselect",
                    )
                }));
                footer.push(line(tr(
                    "↑/↓ 선택  / 검색  r 초기화  Enter 거래  Esc 닫기",
                    "↑/↓ item  / filter  r reset  Enter trade  Esc back",
                )));
            }
        } else {
            footer.push(line(tr(
                "PgUp/PgDn 넘기기  Enter/Esc 닫기",
                "PgUp/PgDn scroll  Enter/Esc close",
            )));
        }
        let space = height.saturating_sub(lines.len() + footer.len() + 1).max(1);
        let wide = width >= 72;
        let pane_width = if wide { (width - 3) / 2 } else { width };
        let column = |i: usize| {
            if let Some(info) = self.info.as_ref().filter(|_| !wide || i != active) {
                let text: Vec<_> = info
                    .lines
                    .iter()
                    .flat_map(|s| panels::wrap(s, pane_width))
                    .collect();
                let pages = text.len().div_ceil(space).max(1);
                let page = usize::from(info.page) % pages;
                let mut out = vec![(AMBER, format!("{}  {}/{}", info.title, page + 1, pages))];
                out.extend(
                    text.into_iter()
                        .skip(page * space)
                        .take(space)
                        .map(|s| (WATER, s)),
                );
                out
            } else {
                self.panes[i].column(pane_width, space)
            }
        };
        if wide {
            let left = column(0);
            let right = column(1);
            for i in 0..left.len().max(right.len()) {
                let cell = |col: &[(u8, String)]| {
                    let (color, text) = col.get(i).map_or((DIM, ""), |(c, t)| (*c, t.as_str()));
                    let label = fit_name(text, pane_width);
                    view.paint(
                        color,
                        format!(
                            "{label}{}",
                            " ".repeat(pane_width.saturating_sub(label.width()))
                        ),
                    )
                };
                lines.push(format!("  {} │ {}", cell(&left), cell(&right)));
            }
        } else {
            lines.extend(
                column(active)
                    .into_iter()
                    .map(|(color, text)| view.paint(color, line(&text))),
            );
        }
        lines.extend(footer);
        lines
    }
}
