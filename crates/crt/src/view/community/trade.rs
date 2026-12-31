//! The screen of a draft: totals and limits from the rules, then one side.
use super::super::{fit_name, View, AMBER, DANGER, DIM, MINT, RUST, WATER};
use super::nested_mark;
use crate::controls::{community::TradeRow, CommunityMenu, Session};
use crt_core::{
    community::{Npc, Refusal},
    World,
};
use unicode_width::UnicodeWidthStr;

/// Break at spaces, so that no part of a refusal is cut off.
fn fold(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split(' ') {
        match lines.last_mut() {
            Some(line) if line.width() + 1 + word.width() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

impl View {
    /// A shop counts full containers of a liquid under the name of the liquid.
    pub(super) fn ware_name(&self, world: &World, row: &TradeRow) -> String {
        let lang = self.language;
        match row
            .physical
            .map_or_else(|| world.bottle(&row.name), |_| None)
        {
            Some(b) => {
                let (vessel, liquid) = (lang.item_name(b.vessel), lang.item_name(b.liquid));
                format!("{vessel} [{liquid} ×{}]", b.charges)
            }
            None => (lang.item_name_by_id(world.map().catalog(), &row.name)).to_owned(),
        }
    }

    /// Liquid name and remaining servings inside a physical vessel row.
    pub(super) fn bottle_liquid_mark(&self, world: &World, id: u64) -> String {
        let Some(stack) = world.contents(id).or_else(|| world.cargo_contents(id)) else {
            return String::new();
        };
        let Some(liquid) = world.item_definition(stack.kind) else {
            return String::new();
        };
        format!(" [{} ×{}]", self.language.item_name(liquid), stack.charges)
    }

    pub(super) fn draft_panel(
        &self,
        session: &Session,
        npc: &Npc,
        cols: u16,
        rows: u16,
    ) -> Vec<String> {
        let menu: &CommunityMenu = &session.community;
        let world = &session.mission.world;
        let lang = self.language;
        let tr = |ko, en| lang.text(ko, en);
        let width = usize::from(cols.saturating_sub(4));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let balance = npc.balance();
        // The frame has its title, place and vitals above this panel.
        let rows = usize::from(rows).saturating_sub(3);
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!(
                    "{}   {}   {}",
                    tr("생존자", "SURVIVORS"),
                    lang.topic(menu.input),
                    tr("일시 정지", "PAUSED")
                )),
            ),
            self.paint(
                MINT,
                line(&format!(
                    "{}   {} {balance}¢",
                    lang.resident_name(world, &npc.name),
                    tr("잔액", "Credit")
                )),
            ),
            self.paint(DIM, line(&"─".repeat(width.min(72)))),
        ];
        let draft = menu.draft();
        let empty = draft.take.is_empty() && draft.give.is_empty() && draft.back.is_empty();
        let mut refusal = Vec::new();
        if let Some(quote) = menu.quote(world, npc) {
            if quote.cost > 0 {
                lines.push(line(&format!(
                    "{} {}¢",
                    tr("수업료", "Tuition"),
                    quote.cost
                )));
            }
            if quote.free {
                lines.push(line(tr("자유 교환", "Free exchange")));
            } else {
                lines.push(line(&format!(
                    "{} {}¢   {} {}¢   {} {:+}¢",
                    tr("받음", "You take"),
                    quote.taken,
                    tr("줌", "You give"),
                    quote.given,
                    tr("거래 후", "After"),
                    quote.settled
                )));
                lines.push(line(&format!(
                    "{} {}¢   {} {}¢",
                    tr("외상 한도", "Trust limit"),
                    quote.credit_limit,
                    tr("갚을 한도", "Can owe you"),
                    quote.willing
                )));
            }
            if !quote.shopkeeper {
                lines.push(line(&format!(
                    "{} {:.1} L  {:.1} kg",
                    tr("여유", "Room"),
                    quote.room_ml as f64 / 1000.0,
                    quote.room_mg as f64 / 1_000_000.0
                )));
            }
            let text = match quote.refusal.filter(|_| !empty || quote.cost > 0) {
                None => None,
                Some(Refusal::Offer) => Some(
                    tr(
                        "그거보단 더 줘야 할 걸.",
                        "You'll need to offer me more than that.",
                    )
                    .to_owned(),
                ),
                Some(Refusal::Credit(n)) => Some(
                    lang.text(
                        &format!("외상은 {n}¢까지만 됩니다."),
                        &format!("Sorry, I'm only willing to extend you {n}¢ in credit."),
                    )
                    .to_owned(),
                ),
                Some(Refusal::Load) => Some(
                    lang.text(
                        &format!(
                            "{}은(는) 그만큼 들 수 없습니다.",
                            lang.resident_name(world, &npc.name)
                        ),
                        &format!("{} can't carry all that.", npc.name),
                    )
                    .to_owned(),
                ),
                Some(Refusal::Surplus(n)) => {
                    let ask = if draft.warned {
                        if session.mission.scenario_world() {
                            tr(
                                "거래하려면 Enter를 다시 누르세요.",
                                "Press Enter again to trade.",
                            )
                        } else {
                            tr("거래하려면 .을 다시 누르세요.", "Press . again to trade.")
                        }
                    } else {
                        ""
                    };
                    Some(
                        format!(
                            "{} {ask}",
                            lang.text(
                                &format!("{n}¢까지만 갚을 수 있습니다. 나머지는 사라집니다."),
                                &format!(
                                    "The most I'm willing to owe you is {n}¢. The rest is lost."
                                ),
                            )
                        )
                        .trim_end()
                        .to_owned(),
                    )
                }
            };
            if let Some(text) = text {
                refusal = fold(&text, width);
            }
        }
        // Leave three rows for the goods and three for the lines below.
        let limit = rows.saturating_sub(lines.len() + refusal.len() + 5).max(1);
        for text in self.unsold(menu, world, npc.id, width, limit) {
            lines.push(self.paint(DIM, line(&text)));
        }
        let buys = menu.input == crate::controls::CommunityInput::Buy;
        if let Some(left) = world.restock_in(npc.id).filter(|_| buys) {
            lines.push(self.paint(DIM, line(&lang.next_delivery(left))));
        }
        let filter = menu.trade_query().unwrap_or_else(|| menu.trade_filter());
        if menu.trade_query().is_some() || !filter.is_empty() {
            let tail = super::super::fit_tail(filter, width.saturating_sub(10));
            let caret = if menu.trade_query().is_some() {
                "_"
            } else {
                ""
            };
            lines.push(self.paint(
                WATER,
                line(&format!("{}  {tail}{caret}", tr("필터", "Filter"))),
            ));
        }
        let goods = menu.goods(world, npc);
        // The refusal, the hint and the close line stay below the list.
        let space = rows.saturating_sub(lines.len() + refusal.len() + 2).max(1);
        if goods.is_empty() {
            lines.push(line(if menu.trade_filter().is_empty() {
                tr("거래할 물품이 없습니다.", "No eligible items.")
            } else {
                tr("아무것도 찾지 못했습니다.", "Nothing found.")
            }));
        }
        let start = menu.index / space * space;
        for (i, row) in goods.iter().enumerate().skip(start).take(space) {
            let (marker, color) = if i == menu.index {
                ('>', AMBER)
            } else {
                (' ', WATER)
            };
            let display = self.ware_name(world, row);
            let chosen = draft.chosen(row);
            let (id, name) = match row.physical {
                Some(id) => {
                    let mut name = self.own_name(world, id, &display).to_string();
                    if world.weapon_instance() == Some(id) {
                        name = format!("{name} {}", tr("(손에 듦)", "(in hand)"));
                    }
                    (format!("#{id} "), name)
                }
                None => (String::new(), display),
            };
            let price = row.price.map_or(String::new(), |n| format!("{n}¢ "));
            // What a sale takes along with a container.
            let inside = (row.physical).map_or(String::new(), |n| {
                format!(
                    "{}{}",
                    self.bottle_liquid_mark(world, n),
                    nested_mark(lang, world, n)
                )
            });
            lines.push(self.paint(
                color,
                line(&format!(
                    "{marker} {} [{chosen}]  {price}{id}×{}  {name}{inside}",
                    i + 1,
                    row.quantity
                )),
            ));
        }
        for text in refusal {
            lines.push(self.paint(DANGER, line(&text)));
        }
        if menu.trade_query().is_some() {
            lines.push(line(tr(
                "이름·ID   c:분류  m:재료  q:기능  -제외",
                "Name/id   c:category  m:material  q:quality  -omit",
            )));
            lines.push(line(tr(
                "Enter 적용   Esc 취소",
                "Enter apply   Esc cancel",
            )));
        } else if session.mission.scenario_world() {
            lines.push(line(tr(
                "Tab 구매/판매  숫자+→ 수량  → 전부  ← 해제",
                "Tab switch  0-9 + → count  → all  ← deselect",
            )));
            lines.push(line(tr(
                "↑/↓ 선택  / 검색  r 초기화  Enter 거래  Esc 닫기",
                "↑/↓ item  / filter  r reset  Enter trade  Esc back",
            )));
        } else {
            lines.push(line(tr(
                "B/S 전환  숫자 수량  L 전부  H 없음  . 확정",
                "B/S side  0-9 amount  L all  H none  . confirm",
            )));
            lines.push(line(tr(
                "\" / Esc 닫기   P 저장   R 재시작   Q 종료",
                "\" / Esc back   P save   R restart   Q quit",
            )));
        }
        lines
    }
}
