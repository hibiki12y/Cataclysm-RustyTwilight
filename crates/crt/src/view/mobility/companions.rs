//! All menu labels, quantities and timing come from the same state the
//! keyboard, replay and graphical action buttons will use.
use super::{
    arrow, fit_name, step_key, told, Language, Session, Told, Tone, View, AMBER, DANGER, DIM, MINT,
    RUST, WATER,
};
use crate::{controls::CompanionChoice, mission::Mission, view::Place};
use crt_core::{
    AnimalProduct, AnimalWorkReport, Direction, LeashAction, Livestock, MechAction, MechStatus,
    MilkUse, Monster, PetArmorAction, PetBagAction, PetPlayReport, PetTrainingReport, RobotReload,
    RobotShutdown,
};

impl Language {
    /// BN names the card in its prompt and in the missing-card notice.
    pub(crate) fn security_card(self, id: &str) -> &'static str {
        if id == "id_military" {
            self.text("군용 ID 카드", "Military ID card")
        } else {
            self.text("산업용 ID 카드", "Industrial ID card")
        }
    }

    /// BN examines a robot from a saddle or a cockpit too, so every
    /// mobility command list offers the card or payment the controls accept.
    pub(in crate::view) fn card_command(self, s: &Session) -> Option<(char, &'static str)> {
        let dir = s.mobility.direction?;
        let w = &s.mission.world;
        if w.robot_card(dir).is_some() {
            Some(('-', self.text("보안 카드", "Security card")))
        } else {
            w.bot_payment(dir)
                .map(|_| ('-', self.text("친선 관계", "Friendship")))
        }
    }

    /// BN lists deactivation last in both friendly menus. A pet mech names
    /// it beside its battery in the cockpit panel instead. A robot that
    /// can only be reloaded names the reload.
    pub(in crate::view) fn shutdown_command(self, s: &Session) -> Option<(char, &'static str)> {
        let w = &s.mission.world;
        if s.mobility.selected_mech(w).is_some() {
            return None;
        }
        let dir = s.mobility.direction?;
        if w.robot_shutdown(dir).is_some() {
            Some(('-', self.text("끄기", "Turn off")))
        } else {
            w.robot_reload(dir)
                .map(|_| ('-', self.text("재장전", "Reload")))
        }
    }

    /// BN prints the `pet` duration in whole units.
    pub(crate) fn friendship_time(self, seconds: u64) -> String {
        let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
        match (h, m, s) {
            (0, 0, s) => format!("{s}{}", self.text("초", " s")),
            (0, m, 0) => format!("{m}{}", self.text("분", " min")),
            (0, m, s) => format!(
                "{m}{} {s}{}",
                self.text("분", " min"),
                self.text("초", " s")
            ),
            (h, m, _) => format!(
                "{h}{} {m}{}",
                self.text("시간", " h"),
                self.text("분", " min")
            ),
        }
    }

    pub(in crate::view) fn livestock_commands(self, s: &Session) -> Vec<(char, &'static str)> {
        let mut actions: Vec<_> = self.card_command(s).into_iter().collect();
        if let Some(stock) = s
            .mobility
            .direction
            .and_then(|dir| s.mission.world.livestock(dir))
        {
            if stock.milk.is_some() {
                actions.push((',', self.text("착유", "Milk")));
            }
            if stock.shearable {
                actions.push(('x', self.text("털 깎기", "Shear")));
            }
        }
        actions
    }

    pub(in crate::view) fn companion_commands(self, s: &Session) -> Vec<(char, &'static str)> {
        let mut actions = vec![];
        let w = &s.mission.world;
        let tr = |ko, en| self.text(ko, en);
        match s.mobility.companion {
            Some(CompanionChoice::PourMilk { .. }) => {
                actions.push(('.', tr("바닥에 붓기", "Pour on ground")));
                if s.mobility
                    .companion_cursor(w)
                    .is_some_and(|(_, len)| len > 1)
                {
                    actions.push(('[', tr("양 줄이기", "Less")));
                    actions.push((']', tr("양 늘리기", "More")));
                }
                let allowed = |dir| crate::controls::MobilityMenu::pour_square(w, dir).is_some();
                if allowed(None) {
                    actions.push(('5', tr("발밑", "At feet")));
                }
                for (dir, label) in self.direction_commands() {
                    if allowed(Some(dir)) {
                        actions.push((step_key(dir), label));
                    }
                }
                if w.animal_work().is_some() {
                    actions.push(('n', tr("작업 취소", "Cancel work")));
                }
                actions.push(('_', tr("돌아가기", "Back")));
                return actions;
            }
            Some(CompanionChoice::Pay { .. }) => {
                let cash = s
                    .mobility
                    .direction
                    .and_then(|dir| w.bot_payment(dir))
                    .is_some_and(|pay| pay.cents > 0);
                if cash {
                    actions.push(('.', tr("결제", "Pay")));
                    actions.push(('\u{8}', tr("지우기", "Erase")));
                } else {
                    actions.push(('.', tr("확인", "Check")));
                }
            }
            Some(CompanionChoice::Card) => {
                if s.mobility
                    .direction
                    .and_then(|dir| w.robot_card(dir))
                    .is_some_and(|card| card.item.is_some())
                {
                    actions.push(('.', tr("카드 긁기", "Swipe card")));
                } else {
                    actions.push(('.', tr("확인", "Check")));
                }
            }
            Some(CompanionChoice::Deactivate) => {
                actions.push(('.', tr("로봇 끄기", "Deactivate")));
            }
            Some(CompanionChoice::Reload { pick: Some(_) }) => {
                actions.push(('.', tr("장전", "Reload")));
            }
            Some(CompanionChoice::Reload { pick: None }) => {
                actions.push(('.', tr("확인", "Check")));
            }
            Some(CompanionChoice::Unload { .. }) => {
                actions.push(('.', tr("탄약 빼기", "Unload")));
            }
            Some(CompanionChoice::Battery { action }) => {
                if let Some(a) = action {
                    let label = match a {
                        MechAction::Insert(_) => tr("배터리 장착", "Insert battery"),
                        MechAction::Remove => tr("배터리 분리", "Remove battery"),
                    };
                    actions.push(('.', label));
                }
            }
            _ => {
                if let Some(stock) = s.mobility.milk_options(w) {
                    if stock.can_drink {
                        actions.push(('e', tr("바로 마시기", "Drink now")));
                    }
                    actions.push(('g', tr("바닥에 붓기", "Pour on ground")));
                }
                if s.husbandry_ready() {
                    actions.push(('.', tr("끝까지 작업", "Finish work")));
                    actions.push(('x', tr("10초 진행", "Work 10 s")));
                }
                if w.animal_work().is_some() {
                    actions.push(('n', tr("작업 취소", "Cancel work")));
                }
            }
        }
        if s.mobility
            .companion_cursor(w)
            .is_some_and(|(_, len)| len > 1)
        {
            actions.push(('[', tr("이전 물품", "Previous item")));
            actions.push((']', tr("다음 물품", "Next item")));
        }
        actions.push(('_', tr("돌아가기", "Back")));
        actions
    }
}

impl Session<'_> {
    fn husbandry_ready(&self) -> bool {
        match self.mobility.companion {
            Some(CompanionChoice::Milk { vessel }) => {
                vessel.is_some()
                    || self.mobility.milk_options(&self.mission.world).is_some()
                        && self
                            .mission
                            .world
                            .animal_work()
                            .map_or(true, |job| job.remaining_moves > 0)
            }
            Some(CompanionChoice::Shear) => {
                self.mission.world.animal_work().is_some()
                    || self
                        .mobility
                        .direction
                        .and_then(|dir| self.mission.world.livestock(dir)?.shear_moves)
                        .is_some()
            }
            _ => false,
        }
    }
}

impl View {
    pub(in crate::view) fn animal_work_feedback(
        &self,
        r: AnimalWorkReport,
        place: impl Into<Place>,
    ) -> Told {
        let place = place.into();
        let tr = |ko, en| self.language.text(ko, en);
        if r.interrupted {
            return told(
                Tone::Danger,
                tr(" 동물 작업이 중단됐습니다.", " Animal work interrupted."),
            );
        }
        if !r.finished && r.remaining_moves == 0 && r.product == AnimalProduct::Milk {
            return told(
                Tone::Warn,
                match place {
                    Place::Screen(_) => tr(
                        " _ 짠 젖을 어떻게 할지 선택하세요.",
                        " _ Choose what to do with the milk.",
                    ),
                    Place::Log => tr(
                        " 젖을 짰지만 아직 담지 않았습니다.",
                        " Milked, but not stored yet.",
                    ),
                },
            );
        }
        if !r.finished {
            return told(
                Tone::Warn,
                format!(
                    " {}  {} {}",
                    match place {
                        Place::Screen(_) => tr("_ 동물 작업 계속", "_ Resume work"),
                        Place::Log => tr("동물 작업 멈춤", "Animal work paused"),
                    },
                    r.remaining_moves,
                    tr("행동력 남음", "moves left")
                ),
            );
        }
        told(
            Tone::Good,
            match r.product {
                AnimalProduct::Milk if r.milk_use == Some(MilkUse::Drink) => {
                    tr(" 갓 짠 젖을 마셨습니다.", " Drank one fresh serving.").to_owned()
                }
                AnimalProduct::Milk if matches!(r.milk_use, Some(MilkUse::Ground { .. })) => {
                    format!(
                        " {} ×{}",
                        tr("바닥에 부은 양", "Poured on ground"),
                        r.produced
                    )
                }
                AnimalProduct::Milk => format!(
                    " {} ×{}  → #{}",
                    tr("착유", "Milk"),
                    r.produced,
                    r.vessel.unwrap_or_default()
                ),
                AnimalProduct::Wool => format!(
                    " {} ×{}   {} −{}",
                    tr("양털", "Wool"),
                    r.produced,
                    tr("가위 전력", "Tool charge"),
                    r.tool_charges
                ),
            },
        )
    }

    pub(super) fn companion_panel(&self, session: &Session, width: usize) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let w = &session.mission.world;
        let menu = &session.mobility;
        let choice = menu.companion.expect("selection");
        let task = w.animal_work();
        let direction = menu.direction.or_else(|| {
            Direction::ALL
                .into_iter()
                .find(|&d| w.player().neighbor(d) == task.map(|t| t.at))
        });
        let info = direction.and_then(|d| w.livestock(d));
        let at = direction.and_then(|d| w.player().neighbor(d));
        let animal = w.monsters().iter().find(|m| Some(m.position) == at);
        let name = animal.map_or("", |m| self.live_monster(&session.mission, m).2);
        let title = match choice {
            CompanionChoice::Milk { .. } => tr("착유", "MILKING"),
            CompanionChoice::PourMilk { .. } => tr("바닥에 붓기", "POUR ON GROUND"),
            CompanionChoice::Shear => tr("털 깎기", "SHEARING"),
            CompanionChoice::Battery { .. } => tr("로봇 배터리", "MECH BATTERY"),
            CompanionChoice::Card => tr("보안 카드", "SECURITY CARD"),
            CompanionChoice::Pay { .. } => tr("친선 관계", "FRIENDSHIP"),
            CompanionChoice::Deactivate => tr("로봇 끄기", "DEACTIVATE"),
            CompanionChoice::Reload { .. } => tr("재장전", "RELOAD"),
            CompanionChoice::Unload { .. } => tr("탄약 빼기", "UNLOAD"),
        };
        let mut lines = vec![
            self.paint(RUST, line(&format!("{title}   {name}"))),
            self.paint(DIM, line(&"─".repeat(width.min(60)))),
        ];
        let (index, len) = menu.companion_cursor(w).expect("valid companion");
        let id_name = |id| {
            w.instance(id).map_or_else(
                || "?".to_owned(),
                |item| self.instance_name(&session.mission, item).to_string(),
            )
        };
        if let CompanionChoice::PourMilk {
            direction, charges, ..
        } = choice
        {
            let stock = info.expect("selected dairy animal");
            let place = direction.map_or_else(
                || tr("5 발밑", "5 at feet").to_owned(),
                |dir| format!("{} {}", step_key(dir), arrow(dir)),
            );
            lines.push(self.paint(
                WATER,
                line(&format!(
                    "{}   {charges}/{}",
                    stock.milk.as_deref().unwrap_or(""),
                    stock.charges
                )),
            ));
            lines.push(line(&format!(
                "{} {}",
                tr("동물에 남음", "Left on animal"),
                stock.charges - charges
            )));
            lines.push(line(&format!(
                "{}   {place}",
                tr("부을 위치", "Destination")
            )));
            lines.push(line(tr("1–9 방향   5 발밑", "1–9 direction   5 at feet")));
            if len > 1 {
                lines.push(line(tr(
                    "[ ] 수량 조절   마지막 다음은 1",
                    "[ ] amount   wraps to 1 after all",
                )));
            }
            lines.push(self.paint(
                MINT,
                line(tr(
                    ". 작업 완료 후 붓기   100 행동력",
                    ". finish and pour   100 moves",
                )),
            ));
            if task.is_some() {
                lines.push(line(tr("N 작업 취소", "N cancel work")));
            }
            lines.push(line(tr(
                "Esc 뒤로   P 저장   Q 종료",
                "Esc back   P save   Q quit",
            )));
            return lines;
        }
        if let CompanionChoice::Pay { minutes } = choice {
            let pay = direction
                .and_then(|dir| w.bot_payment(dir))
                .expect("selected robot");
            let lang = self.language;
            lines.push(line(&format!(
                "{}   {}",
                tr("현금 카드", "Cash cards"),
                dollars(pay.cents)
            )));
            lines.push(line(&format!(
                "{}   {}",
                tr("현재 친선", "Friendship lasts"),
                pay.pet_seconds.map_or_else(
                    || tr("없음", "none").to_owned(),
                    |s| lang.friendship_time(s)
                )
            )));
            if pay.cents == 0 {
                lines.push(self.paint(
                    AMBER,
                    line(tr(
                        "지금은 친선 관계를 연장할 수 없습니다.",
                        "You cannot extend the friendship now.",
                    )),
                ));
            } else {
                let amount = minutes.unwrap_or(pay.max_minutes);
                lines.push(line(&format!(
                    "{}   {}{}",
                    tr("분당 10센트 · 최대", "10 cents/min · max"),
                    pay.max_minutes,
                    tr("분", " min")
                )));
                lines.push(self.paint(
                    WATER,
                    line(&format!(
                        "{}   {amount}{}   {}",
                        tr("구매", "Buy"),
                        tr("분", " min"),
                        dollars(amount * 10)
                    )),
                ));
                lines.push(line(tr(
                    "0–9 분 입력   Backspace 지우기",
                    "0–9 minutes   Backspace erase",
                )));
                lines.push(self.paint(
                    MINT,
                    line(tr(
                        ". / Enter 결제   0분은 취소",
                        ". / Enter pay   0 cancels",
                    )),
                ));
            }
        } else if choice == CompanionChoice::Deactivate {
            let off = direction
                .and_then(|dir| w.robot_shutdown(dir))
                .expect("selected robot");
            let mission = &session.mission;
            let named = |id: &str| {
                w.map()
                    .catalog()
                    .item_kind(id)
                    .map_or("?", |kind| self.item(mission, kind).1)
            };
            lines.push(self.paint(
                WATER,
                line(&format!(
                    "{}   {}",
                    tr("로봇 자리에", "On its square"),
                    named(&off.item)
                )),
            ));
            lines.extend(self.language.shutdown_drops(&off).map(line));
            // One row per id, so a narrow panel never cuts a dropped item.
            lines.extend(
                off.ammo
                    .iter()
                    .map(|(id, n)| line(&format!("{}   {} ×{n}", tr("탄약", "Ammo"), named(id)))),
            );
            lines.push(line(if w.native_robot_items_enabled() {
                tr(
                    "다시 배치하려면 , 에서 로봇 선택 후 A",
                    "To redeploy, select it in , and press A.",
                )
            } else {
                tr(
                    "이 캠페인에서는 다시 배치할 수 없습니다.",
                    "This campaign cannot deploy it again.",
                )
            }));
            lines.push(self.paint(
                MINT,
                line(&format!(
                    "{}   {}{}",
                    tr(". / Enter 끄기", ". / Enter deactivate"),
                    off.moves,
                    tr(" 행동력", " moves")
                )),
            ));
        } else if matches!(
            choice,
            CompanionChoice::Reload { .. } | CompanionChoice::Unload { .. }
        ) {
            let reload = direction
                .and_then(|dir| w.robot_reload(dir))
                .expect("selected robot");
            lines.extend(self.robot_ammo_panel(session, choice, &reload, width));
        } else if choice == CompanionChoice::Card {
            let card = direction
                .and_then(|dir| w.robot_card(dir))
                .expect("selected robot");
            let name = self.language.security_card(card.card);
            lines.push(line(&format!("{}   {name}", tr("필요한 카드", "Required"))));
            if let Some(id) = card.item {
                lines.push(self.paint(WATER, line(&format!("#{id}   {name}"))));
                lines.push(line(tr("카드 한 장을 소모합니다.", "The card is used up.")));
                lines.push(line(if card.mech {
                    tr(
                        "기체는 조종사를 기다리며 움직이지 않습니다.",
                        "The mech waits for a pilot.",
                    )
                } else {
                    tr("로봇이 생존자를 따라옵니다.", "The robot will follow you.")
                }));
                lines.push(self.paint(
                    MINT,
                    line(tr(
                        ". / Enter 카드 긁기   100 행동력",
                        ". / Enter swipe card   100 moves",
                    )),
                ));
            } else {
                lines.push(self.paint(
                    AMBER,
                    line(tr(
                        "이 카드를 갖고 있지 않습니다.",
                        "You do not carry this card.",
                    )),
                ));
            }
        } else if let CompanionChoice::Battery { action } = choice {
            let mech = menu.selected_mech(w).expect("selected mech");
            lines.push(line(&mech.battery));
            match action {
                Some(MechAction::Insert(id)) => {
                    let charges = w.battery(id).expect("carried cell").charges;
                    lines.push(
                        self.paint(WATER, line(&format!("#{id}   {charges}/{}", mech.capacity))),
                    );
                    lines.push(line(tr(
                        ". / Enter 장착   행동력 소모 없음",
                        ". / Enter install   No move cost",
                    )));
                }
                Some(MechAction::Remove) => {
                    lines.push(self.paint(
                        WATER,
                        line(&format!(
                            "#{}   {}/{}",
                            mech.cell.unwrap_or_default(),
                            mech.charges.unwrap_or_default(),
                            mech.capacity
                        )),
                    ));
                    lines.push(line(tr(
                        ". / Enter 분리해 발밑에 놓기",
                        ". / Enter remove to your feet",
                    )));
                }
                None => lines.push(self.paint(
                    AMBER,
                    line(tr(
                        "휴대 중인 호환 배터리가 없습니다.",
                        "No compatible battery in your inventory.",
                    )),
                )),
            }
        } else if let Some(stock) = info {
            let moves = if let Some(job) = task {
                Some(job.remaining_moves)
            } else if choice == CompanionChoice::Shear {
                stock.shear_moves
            } else {
                Some(stock.milk_moves)
            };
            match choice {
                CompanionChoice::Milk { vessel } => {
                    lines.push(line(&format!(
                        "{}   {} ×{}",
                        tr("남은 양", "Available"),
                        stock.milk.as_deref().unwrap_or(""),
                        stock.charges
                    )));
                    if let Some(vessel) =
                        vessel.and_then(|id| stock.vessels.iter().find(|v| v.id == id))
                    {
                        let id = vessel.id;
                        lines.push(self.paint(
                            WATER,
                            line(&format!(
                                "{} #{id}   {}",
                                tr("용기", "Container"),
                                id_name(id)
                            )),
                        ));
                        let amount = stock.charges.min(vessel.room);
                        lines.push(line(&format!(
                            "{} {amount}   {} {}",
                            tr("담을 양", "Collect"),
                            tr("동물에 남음", "Left on animal"),
                            stock.charges - amount
                        )));
                    } else {
                        lines.push(self.paint(
                            AMBER,
                            line(if stock.charges == 0 {
                                tr("젖이 없습니다.", "The udder is empty.")
                            } else if w.native_companion_actions_enabled() {
                                tr("사용 가능한 용기가 없습니다.", "No suitable container.")
                            } else {
                                tr(
                                    "비어 있거나 같은 액체가 든 밀폐 용기가 필요합니다.",
                                    "A watertight container with room is required.",
                                )
                            }),
                        ));
                    }
                    if let Some(options) = menu.milk_options(w) {
                        lines.push(self.paint(
                            WATER,
                            line(if options.can_drink {
                                tr(
                                    "E 바로 마시기   G 바닥에 붓기",
                                    "E drink now   G pour on ground",
                                )
                            } else {
                                tr("G 바닥에 붓기", "G pour on ground")
                            }),
                        ));
                    }
                }
                CompanionChoice::Shear => {
                    lines.push(line(tr(
                        "완료하면 발밑에 양털 22개를 놓습니다.",
                        "Finish to place 22 wool staples at your feet.",
                    )));
                    let tool = task.and_then(|j| j.tool).or(stock.shears);
                    if let Some(id) = tool {
                        lines.push(self.paint(WATER, line(&format!("#{id}   {}", id_name(id)))));
                        if let Some(n) = w.tool_charges(id) {
                            let cost = w
                                .instance(id)
                                .and_then(|it| w.item_definition(it.kind))
                                .map_or(0, |d| d.charges_per_use);
                            lines.push(line(&format!(
                                "{} {n} → {}",
                                tr("도구 전력", "Tool charge"),
                                n.saturating_sub(cost)
                            )));
                        }
                    }
                    if moves.is_none() {
                        let reason = self.language.shear_refusal(&stock, tool.is_some());
                        lines.push(self.paint(AMBER, line(&reason)));
                    }
                }
                _ => unreachable!(),
            }
            if let Some(moves) = moves {
                let total = task.map_or(moves, |t| t.total_moves);
                lines.push(line(&format!(
                    "{} {moves}/{total}",
                    tr("남은 행동력", "Moves left")
                )));
            }
            let temporary = task.map_or_else(
                || animal.and_then(|m| w.pet_leash(m)).is_some_and(|s| !s.tied),
                |j| j.temporary_tie,
            );
            lines.push(line(if temporary {
                tr("작업 중에만 동물을 묶습니다.", "Tied only during work.")
            } else {
                tr(
                    "원래 묶여 있던 줄을 유지합니다.",
                    "The existing tether stays in place.",
                )
            }));
            if session.husbandry_ready() {
                lines.push(self.paint(
                    MINT,
                    line(tr(". 완료   X 10초 진행", ". finish   X work 10 s")),
                ));
            }
            if task.is_some() {
                lines.push(line(tr(
                    "N 작업 취소   _ 메뉴 닫기",
                    "N cancel work   _ close menu",
                )));
            }
        }
        if len > 1 {
            lines.push(line(&format!(
                "[ ] {}   {}/{len}",
                tr("물품 선택", "select item"),
                index + 1
            )));
        }
        lines.push(line(tr(
            "Esc 뒤로   P 저장   Q 종료",
            "Esc back   P save   Q quit",
        )));
        lines
    }

    /// BN's `%s %d/%d` slot rows, then the chosen ammo and its commit row.
    fn robot_ammo_panel(
        &self,
        session: &Session,
        choice: CompanionChoice,
        reload: &RobotReload,
        width: usize,
    ) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let mission = &session.mission;
        let named = |id: &str| {
            mission
                .world
                .map()
                .catalog()
                .item_kind(id)
                .map_or(id.to_owned(), |kind| self.item(mission, kind).1.to_owned())
        };
        let (chosen, ammo) = match choice {
            CompanionChoice::Reload { pick: Some((s, a)) } => (Some(s), Some(a)),
            CompanionChoice::Unload { pick: (s, a) } => (Some(s), Some(a)),
            _ => (None, None),
        };
        let slot = chosen.and_then(|s| reload.slots.get(usize::from(s)));
        let mut lines: Vec<_> = reload
            .slots
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let row = line(&format!("{} {}/{}", named(&s.shown), s.loaded, s.capacity));
                if chosen.map(usize::from) == Some(i) {
                    self.paint(WATER, row)
                } else {
                    row
                }
            })
            .collect();
        let commit = |ko: &'static str, en: &'static str| {
            self.paint(
                MINT,
                line(&format!(
                    "{}   {}{}",
                    tr(ko, en),
                    reload.moves,
                    tr(" 행동력", " moves")
                )),
            )
        };
        match (choice, slot, ammo) {
            (CompanionChoice::Reload { .. }, Some(slot), Some(a)) => {
                let held = &slot.carried[usize::from(a)];
                lines.push(line(&format!(
                    "{}   {} ×{}",
                    tr("휴대", "Carried"),
                    named(&held.id),
                    held.count
                )));
                lines.push(line(&format!(
                    "{}   {}",
                    tr("장전량", "Loads"),
                    slot.missing().min(held.count)
                )));
                lines.push(commit(". / Enter 장전", ". / Enter reload"));
            }
            (CompanionChoice::Unload { .. }, Some(slot), Some(a)) => {
                let held = &slot.ammo[usize::from(a)];
                lines.push(line(&format!(
                    "{} ×{} {}",
                    named(&held.id),
                    held.count,
                    tr("→ 소지품", "→ inventory")
                )));
                lines.push(commit(". / Enter 탄약 빼기", ". / Enter unload"));
            }
            _ => {
                lines.push(self.paint(
                    AMBER,
                    line(if reload.full() {
                        tr(
                            "무기가 이미 가득 찼습니다.",
                            "The weapons are already fully loaded.",
                        )
                    } else {
                        tr("호환 탄약이 없습니다.", "You need compatible ammo.")
                    }),
                ));
                lines.push(line(tr(
                    ". / Enter 확인   행동력 소모 없음",
                    ". / Enter check   No move cost",
                )));
            }
        }
        lines
    }

    pub(super) fn mech_panel(
        &self,
        s: &Session,
        width: usize,
        mech: &MechStatus,
        tile: &str,
    ) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let w = &s.mission.world;
        let m = w
            .ridden_animal()
            .or_else(|| w.animal_at(w.player().neighbor(s.mobility.direction?)?))
            .expect("mech");
        let name = self.live_monster(&s.mission, m).2;
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!("{}   {name}", tr("탑승형 로봇", "MECH"))),
            ),
            line(&format!(
                "HP {}/{}   {} +{}",
                m.hp,
                m.max_hp(),
                tr("힘", "Strength"),
                mech.strength_bonus
            )),
            self.paint(
                if mech.charges.unwrap_or(0) == 0 {
                    DANGER
                } else {
                    WATER
                },
                line(&match mech.charges {
                    Some(charge) => format!(
                        "{} #{}, {charge}/{}",
                        tr("배터리", "Battery"),
                        mech.cell.unwrap_or_default(),
                        mech.capacity
                    ),
                    None => tr("배터리 없음", "No battery installed").to_owned(),
                }),
            ),
            line(if mech.defensive {
                tr(
                    "기체를 겨냥한 공격이 조종사에게 빗맞지 않습니다.",
                    "Hits aimed at this mech cannot divert to you.",
                )
            } else {
                tr(
                    "개방형 조종석 · 기체 피격 시 조종사도 위험",
                    "Open cockpit · mech hits may divert to you",
                )
            }),
        ];
        if let Some(tick) = mech.next_charge {
            lines.push(self.paint(
                WATER,
                line(&format!(
                    "{}  +{}   {}s",
                    tr("다음 자가 충전", "Next recharge"),
                    tick.gain,
                    tick.in_moves.div_ceil(100)
                )),
            ));
        }
        if let (Some(gun), Some(cost)) = (&mech.weapon, mech.shot_cost) {
            lines.push(line(&format!(
                "{gun}   {cost} {}",
                tr("전력/발", "power/shot")
            )));
        }
        lines.push(self.paint(DIM, line(&"─".repeat(width.min(60)))));
        lines.push(line(tile));
        if w.piloting_mech() {
            lines.push(line(&format!(
                "{} {}   {} −{}",
                tr("속도", "Speed"),
                w.speed(),
                tr("기승 회피", "Mounted dodge"),
                w.mounted_dodge_penalty()
            )));
            lines.push(line(tr(
                "U 서기   C 웅크리기   1–9 방향   D 내리기",
                "U stand   C crouch   1–9 exit   D dismount",
            )));
            lines.push(line(tr(
                "이동 전력   걷기 2 · 웅크리기 1 · 달리기 3",
                "Move power   walk 2 · crouch 1 · run 3",
            )));
            if let Some((key, label)) = self.language.card_command(s) {
                lines.push(self.paint(AMBER, line(&format!("{key} {label}"))));
            }
            if mech.weapon.is_some() {
                lines.push(line(tr(
                    "메뉴를 닫고 * 조준 · 발사",
                    "Close menu, then * aim and fire",
                )));
            }
        } else {
            let off = s
                .mobility
                .direction
                .and_then(|dir| w.robot_shutdown(dir))
                .is_some();
            lines.push(self.paint(
                AMBER,
                line(if off {
                    tr(
                        "- 배터리 장착·분리·로봇 끄기   M 탑승",
                        "- battery, deactivate   M pilot mech",
                    )
                } else {
                    tr("- 배터리 장착·분리   M 탑승", "- battery   M pilot mech")
                }),
            ));
            if mech.weapon.is_some() && w.weapon_instance().is_some() {
                lines.push(line(tr(
                    "탑승하기 전에 손에 든 무기를 치우세요.",
                    "Stow your weapon before boarding.",
                )));
            }
        }
        if mech.charges == Some(0) {
            lines.push(self.paint(
                DANGER,
                line(tr(
                    "전력 부족 · 이동 및 공격 불가",
                    "No power for movement or attacks",
                )),
            ));
        }
        if s.mobility.blocked {
            lines.push(self.paint(
                DANGER,
                line(tr("지금은 할 수 없습니다.", "Action unavailable.")),
            ));
        }
        lines.push(line(tr(
            "_ / Esc 닫기   P 저장   Q 종료",
            "_ / Esc back   P save   Q quit",
        )));
        lines
    }
}

/// Cash-card charges are cents.
fn dollars(cents: u64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

/// Words that the list of animal actions shares with the panels above. The
/// list itself is in `controls/mobility/actions.rs`.
impl Language {
    fn plain(self) -> View {
        View {
            language: self,
            color: false,
        }
    }

    pub(crate) fn creature_label(self, game: &Mission, m: &Monster, dir: Direction) -> String {
        format!("{} {}", arrow(dir), self.plain().live_monster(game, m).2)
    }

    /// One physical item, with its id as in the item menus.
    pub(crate) fn item_label(self, game: &Mission, id: u64) -> String {
        let view = self.plain();
        let item = game.world.instance(id);
        let name = item.map_or("?".into(), |item| {
            view.instance_name(game, item).to_string()
        });
        format!("#{id} {name}")
    }

    pub(crate) fn kind_label(self, game: &Mission, id: &str) -> String {
        let kind = game.world.map().catalog().item_kind(id);
        kind.map_or(id, |kind| self.plain().item(game, kind).1)
            .to_owned()
    }

    pub(crate) fn leash_words(self, action: LeashAction) -> (&'static str, &'static str) {
        (self.leash_action(action), self.leash_feedback(action))
    }

    pub(crate) fn bag_report(self, action: PetBagAction) -> &'static str {
        self.bag_feedback(action)
    }

    pub(crate) fn armor_report(self, action: PetArmorAction) -> &'static str {
        self.armor_feedback(action)
    }

    pub(crate) fn play_words(self, resuming: bool) -> &'static str {
        self.play_verb(resuming)
    }

    pub(crate) fn play_report(self, report: PetPlayReport) -> String {
        self.plain().play_feedback(report).1
    }

    pub(crate) fn training_words(self, resuming: bool) -> &'static str {
        self.training_verb(resuming)
    }

    pub(crate) fn training_report(self, report: PetTrainingReport) -> String {
        self.plain().training_feedback(report).1
    }

    pub(crate) fn animal_work_report(self, report: AnimalWorkReport) -> String {
        self.plain().animal_work_feedback(report, Place::Log).1
    }

    pub(crate) fn friendship_report(self, seconds: u64) -> String {
        format!(
            "{}{}{}",
            self.text("친선이 깊어져 ", "Friendship grows: it follows you for "),
            self.friendship_time(seconds),
            self.text(" 동안 따라옵니다.", ".")
        )
    }

    /// Where the gear of a robot goes when it is turned off, in BN's order.
    pub(crate) fn shutdown_drops(self, off: &RobotShutdown) -> impl Iterator<Item = &'static str> {
        [
            (
                off.bag_contents,
                "가방 내용물 → 발밑",
                "Bag contents → your feet",
            ),
            (off.bag, "가방 → 발밑", "Bag → your feet"),
            (off.armor, "갑옷 → 로봇 자리", "Armor → its square"),
            (off.leash, "목줄 → 소지품", "Leash → inventory"),
            (off.tack, "마구 → 소지품", "Tack → inventory"),
            (off.battery, "배터리 → 발밑", "Battery → your feet"),
        ]
        .into_iter()
        .filter(|&(shown, ..)| shown)
        .map(move |(_, ko, en)| self.text(ko, en))
    }

    /// Why `shear_moves` is missing for a shearable animal.
    pub(crate) fn shear_refusal(self, stock: &Livestock, tool: bool) -> String {
        if stock.winter {
            self.text("겨울에는 털을 깎을 수 없습니다.", "Cannot shear in winter.")
        } else if stock.sheared_seconds > 0 {
            let wait = self.text("털이 자랄 때까지", "Regrowth in");
            return format!("{wait} {}s", stock.sheared_seconds);
        } else if !tool {
            self.text(
                "사용 가능한 가위를 휴대하세요.",
                "Carry a working pair of shears.",
            )
        } else {
            self.text("지금은 작업할 수 없습니다.", "Cannot work here now.")
        }
        .to_owned()
    }
}
