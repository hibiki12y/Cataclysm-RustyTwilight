//! The list of nearby work as data, and what the game says after a command of
//! work. Everything about a job comes from its offer, so no job is named here.

use crt_core::{
    work::{Ask, Interruption, Job, Offer, Target, Words, Work, WorkEnd, WorkReport},
    Direction, World,
};

use super::super::{
    fit_name,
    marks::{Mark, Shape, Tone},
    panels::{ListPanel, PanelRow},
    seconds, Language, View,
};
use crate::{controls::Session, messages::Message};

/// Columns of the name of a tool in a detail.
const TOOL_NAME: usize = 40;

/// World moves as seconds below a minute, then as whole seconds rounded up.
fn time(moves: u32) -> String {
    if moves < 6000 {
        return format!("{}s", seconds(moves.into()));
    }
    let secs = moves.div_ceil(100);
    if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h {:02}m", secs / 3600, secs % 3600 / 60)
    }
}

/// Rounded down, so that 100% never appears before the end.
fn percent(work: &Work) -> u64 {
    u64::from(work.worked) * 100 / u64::from(work.total.max(1))
}

impl Language {
    pub(crate) fn work_list(self, game: &Session) -> ListPanel {
        let world = &game.mission.world;
        let offers = crate::controls::homestead::work::nearby_menu_offers(world);
        self.work_rows(game, offers, world.current_work())
    }

    /// The rows of these offers: the paused work first, then what can be done,
    /// then what cannot.
    pub(crate) fn work_rows(
        self,
        game: &Session,
        offers: Vec<Offer>,
        work: Option<&Work>,
    ) -> ListPanel {
        let tr = |ko, en| self.text(ko, en);
        let world = &game.mission.world;
        let paused = work.and_then(|work| Some((work, game.paused_work(work, &offers)?)));
        let here = paused
            .as_ref()
            .filter(|(work, _)| work.zone == world.active_zone())
            .map(|(work, _)| *work);
        let others = offers
            .iter()
            .filter(|offer| !here.is_some_and(|w| w.continues(offer.job.id, &offer.order)));
        let (ready, refused): (Vec<_>, Vec<_>) = others.partition(|offer| offer.plan.is_ok());
        let mut rows = Vec::new();
        let mut marks: Vec<Mark> = Vec::new();
        let mut mark = |at, shape, tone| {
            let mark = Mark {
                at,
                shape,
                tone,
                glyph: None,
            };
            if !marks.contains(&mark) {
                marks.push(mark);
            }
        };
        if let Some((work, paused)) = &paused {
            let line = &paused.line;
            let near = work.zone == world.active_zone();
            let place = if near {
                self.work_place(game, &line.order.target)
            } else {
                tr("다른 구역", "Another area").into()
            };
            if let (true, Target::Square(p)) = (near, &line.order.target) {
                mark(*p, Shape::Frame, Tone::Warn);
            }
            let cells = [
                self.work_title(game, line),
                place,
                format!("{}%", percent(work)),
            ];
            let mut row = PanelRow::new(paused.row, cells);
            let left = world.work_time(work).unwrap_or(work.remaining());
            let left = format!("{} {}", tr("남은 시간", "time left"), time(left));
            let note = line.plan.as_ref().ok().and_then(|plan| plan.note.as_ref());
            let mut detail = Vec::new();
            match &line.plan {
                Err(words) => detail.extend([self.said(words), left]),
                Ok(_) => {
                    detail.push(left);
                    detail.extend(self.work_amount(&line.ask));
                    detail.extend(note.map(|words| self.said(words).to_owned()));
                    if line.job.interruption == Interruption::Restart {
                        let now = "바로 이어서 하지 않으면 진행도가 사라집니다.";
                        detail.push(tr(now, "Go on now, or the progress is lost.").into());
                    }
                    if near {
                        detail.extend(self.work_tool(game, line));
                    }
                }
            }
            row.detail = detail.join("   ");
            // Always open to Enter and X, or it could not be given up.
            rows.push(row);
        }
        for offer in ready.into_iter().chain(refused) {
            let state = match &offer.plan {
                Ok(plan) if plan.moves == 0 => tr("즉시", "At once").into(),
                Ok(plan) => {
                    let new = Work::new(world, offer.job, offer.order.clone(), plan);
                    time(world.work_time(&new).unwrap_or(plan.moves))
                }
                Err(_) => tr("불가", "No").into(),
            };
            let cells = [
                self.work_title(game, offer),
                self.work_place(game, &offer.order.target),
                state.clone(),
            ];
            let mut row = PanelRow::new(offer.row(), cells);
            row.detail = match &offer.plan {
                Err(words) => self.said(words),
                Ok(plan) => {
                    let mut detail = vec![if plan.moves == 0 {
                        state
                    } else {
                        format!("{} {state}", tr("시간", "time"))
                    }];
                    // What the job gives or costs comes before the warnings.
                    detail.extend(self.work_amount(&offer.ask));
                    detail.extend(plan.note.as_ref().map(|note| self.said(note)));
                    if plan.moves > 0 && offer.job.interruption == Interruption::Restart {
                        detail.push(
                            tr(
                                "멈추면 바로 이어서 하지 않는 한 처음부터 다시 해야 합니다.",
                                "If interrupted, go on at once or start over.",
                            )
                            .into(),
                        );
                    }
                    if let Some((_, paused)) = &paused {
                        // The engine never gives back work that cannot resume,
                        // however fast the other one is done.
                        if paused.line.job.interruption == Interruption::Restart {
                            detail.push(
                                tr(
                                    "시작하면 쉬던 작업은 사라집니다.",
                                    "Starting this loses the paused work.",
                                )
                                .into(),
                            );
                        } else if plan.moves > 0 {
                            detail.push(
                                tr(
                                    "도중에 멈추면 쉬던 작업은 사라집니다.",
                                    "If this stops early, the paused work is lost.",
                                )
                                .into(),
                            );
                        }
                    }
                    detail.extend(self.work_tool(game, offer));
                    if let Target::Square(p) = offer.order.target {
                        if p != world.player() {
                            mark(p, Shape::Dot { size: 6 }, Tone::Good);
                        }
                    }
                    detail.join("   ")
                }
            };
            row.enabled = offer.plan.is_ok();
            rows.push(row);
        }
        let title = if rows.is_empty() {
            tr(
                "주변 작업: 할 수 있는 일이 없습니다",
                "Nearby work: nothing to do here",
            )
        } else {
            tr("주변 작업", "Nearby work")
        };
        let mut list = ListPanel::new("work", title);
        if !rows.is_empty() {
            list.action('.', tr("시작·계속", "Start / go on"));
            list.action('m', tr("10분만", "Ten minutes"));
            if paused.is_some() {
                list.action('x', tr("포기", "Give up"));
            }
        }
        list.rows = rows;
        list.marks = marks;
        list
    }

    pub(crate) fn said(self, words: &Words) -> String {
        if self.korean() {
            let text = self.localize_skill_words(&words.ko);
            Self::korean_names(&text)
        } else {
            self.localize_skill_words(&words.en)
        }
    }

    /// Replace raw skill IDs emitted by `world::exercise::jobs` with
    /// localized skill names in both Korean and English (#456).
    fn localize_skill_words(self, text: &str) -> String {
        if let Some(id) = text.strip_prefix("기술: ") {
            return format!("기술: {}", self.skill(id));
        }
        if let Some(id) = text.strip_prefix("Skill: ") {
            return format!("Skill: {}", self.skill(id));
        }
        if let Some(rest) = text
            .strip_prefix("이 도구로 훈련하려면 ")
            .and_then(|s| s.strip_suffix("이(가) 필요합니다."))
        {
            if let Some((id, need)) = rest.rsplit_once(' ') {
                return format!(
                    "이 도구로 훈련하려면 {} {need}이(가) 필요합니다.",
                    self.skill(id)
                );
            }
        }
        if let Some(rest) = text
            .strip_prefix("Your skill isn't high enough yet (requires ")
            .and_then(|s| s.strip_suffix(")."))
        {
            if let Some((need, id)) = rest.split_once(' ') {
                return format!(
                    "Your skill isn't high enough yet (requires {need} {}).",
                    self.skill(id)
                );
            }
        }
        if let Some(rest) = text
            .strip_prefix("이 도구로는 ")
            .and_then(|s| s.strip_suffix("보다 높일 수 없습니다."))
        {
            if let Some((id, most)) = rest.split_once("을(를) ") {
                return format!(
                    "이 도구로는 {}을(를) {most}보다 높일 수 없습니다.",
                    self.skill(id)
                );
            }
        }
        if let Some(rest) = text
            .strip_prefix("You can't train your ")
            .and_then(|s| s.strip_suffix(" using that."))
        {
            if let Some((id, most)) = rest.split_once(" beyond ") {
                return format!(
                    "You can't train your {} beyond {most} using that.",
                    self.skill(id)
                );
            }
        }
        text.to_owned()
    }

    pub(crate) fn work_label(self, game: &Session, offer: &Offer) -> Option<String> {
        let label = offer.label.as_ref()?;
        let item = offer
            .label_item(&game.mission.world)
            .and_then(|id| self.work_item(game, id));
        Some(item.map_or_else(|| self.said(label), |(name, _)| name))
    }

    fn work_title(self, game: &Session, offer: &Offer) -> String {
        let world = &game.mission.world;
        let mut title = self.text(offer.job.name.0, offer.job.name.1).to_owned();
        let vehicle = (offer.job.vehicle)(&offer.order).and_then(|id| world.vehicle(id));
        if let Some(vehicle) = vehicle {
            title.push_str(&format!(": {}", self.vehicle_name(world, vehicle)));
        }
        if let Some(label) = self.work_label(game, offer) {
            title.push_str(&format!(": {label}"));
        }
        title
    }

    fn work_item(self, game: &Session, id: u64) -> Option<(String, bool)> {
        let item = game.mission.world.instance(id)?;
        let view = View {
            language: self,
            color: false,
        };
        let name = view.instance_name(&game.mission, item).to_string();
        Some((name, item.position.is_none()))
    }

    fn work_tool(self, game: &Session, offer: &Offer) -> Option<String> {
        let (name, _) = self.work_item(game, offer.order.tool?)?;
        // An imported item can have a very long label.
        let name = fit_name(&name, TOOL_NAME);
        Some(format!("{} {name}", self.text("도구", "tool")))
    }

    fn work_amount(self, ask: &Ask) -> Option<String> {
        match ask {
            Ask::Amount { most } => Some(format!("{} 1-{most}", self.text("수량", "amount"))),
            _ => None,
        }
    }

    /// Where the target is, for a target on the floor of the survivor.
    fn work_place(self, game: &Session, target: &Target) -> String {
        let tr = |ko, en| self.text(ko, en);
        let world = &game.mission.world;
        match *target {
            Target::Neighbor(dir) => {
                let side = self
                    .direction_commands()
                    .into_iter()
                    .find_map(|(d, name)| (dir == d).then_some(name))
                    .expect("compass direction");
                let name = world
                    .neighbor_interior(dir)
                    .map(|cell| {
                        self.terrain_or_furniture_name(cell.furniture.unwrap_or(cell.terrain))
                    })
                    .unwrap_or_else(|| tr("보이지 않음", "Out of sight"));
                format!("{side}  {name}")
            }
            Target::Square(p) => {
                let player = world.player();
                let toward = |d: &Direction| player.neighbor(*d) == Some(p);
                let side = if p == player {
                    tr("발밑", "Underfoot")
                } else {
                    self.direction_commands()
                        .into_iter()
                        .find_map(|(d, name)| toward(&d).then_some(name))
                        .unwrap_or_else(|| tr("멀리", "Away"))
                };
                format!("{side}  {}", self.site_name(&game.mission, p))
            }
            Target::Item(id) => match self.work_item(game, id) {
                Some((name, true)) => format!("{name}  {}", tr("소지", "carried")),
                Some((name, false)) => format!("{name}  {}", tr("바닥", "ground")),
                None => tr("물품", "Item").into(),
            },
            Target::Corpse(slot) => {
                let mut bodies = world.corpses();
                let body = bodies.find(|body| body.slot == slot);
                let data = world.map().catalog();
                let monster = body.map_or("", |body| self.monster_name_by_id(data, &body.monster));
                format!("{}  {monster}", tr("시체", "Corpse"))
                    .trim_end()
                    .into()
            }
            Target::Here => tr("이 자리", "Here").into(),
        }
    }
}

/// One line about a command of work, in one language.
fn line(language: Language, world: &World, job: &Job, report: &WorkReport) -> String {
    let tr = |ko, en| language.text(ko, en);
    let name = language.text(job.name.0, job.name.1);
    let spent = time(report.moves);
    let record = world.current_work().filter(|work| work.job == job.id);
    let done = record.map_or(0, percent);
    let said: Vec<String> = report.said.iter().map(|w| language.said(w)).collect();
    let said = said.join(" ");
    let mut text = match &report.end {
        WorkEnd::Finished if said.is_empty() => {
            return format!("{}: {name}  {spent}", tr("완료", "Done"))
        }
        WorkEnd::Finished => return format!("{said}  {spent}"),
        WorkEnd::Spent => {
            let left = record.map_or(0, |w| world.work_time(w).unwrap_or(w.remaining()));
            format!("{name} {done}%   {} {}", time(left), tr("남음", "left"))
        }
        WorkEnd::Disturbed if record.is_some() => format!(
            "{}: {name} {done}%   {}",
            tr("작업 중단", "Interrupted"),
            tr("' 로 이어서", "' to go on")
        ),
        WorkEnd::Disturbed => format!(
            "{}: {name}   {}",
            tr("작업 중단", "Interrupted"),
            tr("처음부터 다시 해야 합니다.", "You must start again.")
        ),
        WorkEnd::Stopped(words) if record.is_some() => {
            format!("{}   {name} {done}%", language.said(words))
        }
        WorkEnd::Stopped(words) => language.said(words),
    };
    if !said.is_empty() {
        text.push_str("   ");
        text.push_str(&said);
    }
    text
}

impl Message {
    /// What a command of `job` did. `world` is the one after it.
    pub(crate) fn of_work(world: &World, job: &Job, report: &WorkReport) -> Self {
        let tone = match report.end {
            WorkEnd::Finished => Tone::Good,
            WorkEnd::Spent => Tone::Plain,
            WorkEnd::Disturbed | WorkEnd::Stopped(_) => Tone::Warn,
        };
        let text = |language| line(language, world, job, report);
        Self::new(tone, &text(Language::Ko), &text(Language::En))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: `Language::said` replaces raw exercise skill IDs like `speech`
    /// with localized skill names in both Korean and English across plan and
    /// level-bound messages. Why: #456 displayed `기술: speech` on `f_bigmirror`.
    /// How: pass the exact `world::exercise::jobs` `Words` through `said`.
    #[test]
    fn exercise_skill_words_are_localized() {
        let note = Words::new("기술: speech", "Skill: speech");
        assert_eq!(Language::Ko.said(&note), "기술: 대화술");
        assert_eq!(Language::En.said(&note), "Skill: Speaking");

        let low = Words::new(
            "이 도구로 훈련하려면 speech 2이(가) 필요합니다.",
            "Your skill isn't high enough yet (requires 2 speech).",
        );
        assert_eq!(
            Language::Ko.said(&low),
            "이 도구로 훈련하려면 대화술 2이(가) 필요합니다."
        );
        assert_eq!(
            Language::En.said(&low),
            "Your skill isn't high enough yet (requires 2 Speaking)."
        );

        let high = Words::new(
            "이 도구로는 speech을(를) 4보다 높일 수 없습니다.",
            "You can't train your speech beyond 4 using that.",
        );
        assert_eq!(
            Language::Ko.said(&high),
            "이 도구로는 대화술을(를) 4보다 높일 수 없습니다."
        );
        assert_eq!(
            Language::En.said(&high),
            "You can't train your Speaking beyond 4 using that."
        );
    }
}
