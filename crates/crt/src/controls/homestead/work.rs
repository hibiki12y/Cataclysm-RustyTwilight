//! The list of work around the survivor: the key `'`.
//!
//! The jobs are rows of tables in the core (`crt_core::work`). This list shows
//! `World::nearby_offers`, starts, continues and gives up work and reports the
//! end, so a new job needs no line here. Another list that offers a job calls
//! [`begin`], so that budget, report and record are the same everywhere.

use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    gates,
    work::{Answer, Ask, Job, Offer, Order, Plan, Target, Words, Work, WorkEnd, WorkReport},
    Point, World, MOVES_PER_TURN,
};

use super::super::{
    panels::{Deed, PanelDef, Step, TEXT_LIMIT},
    Session,
};
use crate::messages::Message;

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "work",
    key: Some('\''),
    label: ("주변 작업", "Nearby work"),
    available: |game| {
        let world = &game.mission.world;
        world.in_wave(gates::W_WORKSITE_MENU)
            && world.jobs_enabled()
            && !game.mission.phase.finished()
            && world.survivor().is_some()
            && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
    },
    open: |_| Step::Free,
    content: |game, _, language| language.work_list(game),
    choose,
};

/// Ten minutes, the most that one press of M spends. A command cannot be
/// stopped by a key, so this stands in for BN's pause key.
const SHORT: u32 = 600 * MOVES_PER_TURN;
/// How far from its target a job can change the ground. A felled tree reaches
/// this far.
const REACH: u16 = 4;

fn refusal(words: Words) -> anyhow::Error {
    anyhow::Error::new(words)
}

/// Start `order`, or go on with it if it is the paused work.
pub(crate) fn begin(game: &mut Session, job: &str, order: Order, budget: u32) -> Result<Step> {
    let job = Job::named(job).context("unknown job")?;
    let target = order.target.clone();
    run(game, job, &target, |world| {
        world.start_work(job.id, order, budget)
    })
}

/// Go on with the paused work and keep the answer that it has.
fn go_on(game: &mut Session, budget: u32) -> Result<Step> {
    let work = game.mission.world.current_work();
    let work = work.context("no work in progress")?;
    let job = Job::named(&work.job).context("unknown job")?;
    let target = work.order.target.clone();
    run(game, job, &target, |world| world.continue_work(budget))
}

fn ground<'a>(world: &'a World, p: Point) -> Option<(&'a str, Option<&'a str>)> {
    let cell = world.map().at(p)?;
    let furniture = cell.furniture.as_ref().map(|f| f.id.as_str());
    Some((cell.terrain.id.as_str(), furniture))
}

/// Work on a copy of the world, keep the stairs and region exits open, and
/// report what happened.
fn run(
    game: &mut Session,
    job: &'static Job,
    target: &Target,
    act: impl FnOnce(&mut World) -> Result<WorkReport>,
) -> Result<Step> {
    let before = &game.mission.world;
    let mut next = before.clone();
    let report = act(&mut next)?;
    // Only a change may be recorded.
    if report.moves == 0
        && report.end != WorkEnd::Finished
        && next.current_work() == before.current_work()
    {
        match report.end {
            WorkEnd::Stopped(words) => return Err(refusal(words)),
            _ => bail!("no work was done"),
        }
    }
    if let Target::Square(p) = *target {
        if game.mission.levels_enabled() && next.active_zone() == before.active_zone() {
            let span = |v: u16| v.saturating_sub(REACH)..=v.saturating_add(REACH);
            for q in span(p.y).flat_map(|y| span(p.x).map(move |x| Point { x, y })) {
                if ground(before, q) != ground(&next, q) {
                    game.mission.check_passages(&next, q)?;
                }
            }
        }
    }
    let disturbed = report.end == WorkEnd::Disturbed;
    let message = Message::of_work(&next, job, &report);
    game.mission.world = next;
    let alive = game.mission.world.hp() > 0;
    // Back to the map, so that the player sees the danger.
    if disturbed || !alive {
        game.cancel();
    }
    if alive {
        game.tell(message);
    }
    Ok(Step::Changed)
}

impl Session<'_> {
    /// The paused work as a line of the list, with the reason when it cannot
    /// go on. `offers` are those of the menu.
    pub(crate) fn paused_work(&self, work: &Work, offers: &[Offer]) -> Option<Offer> {
        let listed = offers.iter().map(|offer| offer.job);
        let job = Job::named(&work.job).or_else(|| {
            let mut listed = listed;
            listed.find(|job| job.id == work.job)
        })?;
        let mut line = Offer {
            job,
            order: work.order.clone(),
            label: None,
            ask: Ask::Nothing,
            plan: Ok(Plan {
                moves: work.remaining(),
                note: None,
            }),
        };
        let away = || {
            Words::new(
                "작업할 곳에서 떨어져 있습니다.",
                "You are away from this work.",
            )
        };
        if work.zone != self.mission.world.active_zone() {
            line.plan = Err(away());
            return Some(line);
        }
        let row = line.row();
        let same = offers
            .iter()
            .filter(|offer| work.continues(offer.job.id, &offer.order))
            .min_by_key(|offer| offer.row() != row);
        match same {
            Some(offer) => {
                line.label.clone_from(&offer.label);
                if let Err(words) = &offer.plan {
                    line.plan = Err(words.clone());
                }
            }
            None => line.plan = Err(away()),
        }
        Some(line)
    }
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let offers = game.mission.world.nearby_offers();
    let work = game.mission.world.current_work().cloned();
    decide(game, offers, work.as_ref(), row, deed)
}

/// Settle a row of these offers and this paused work.
fn decide(
    game: &mut Session,
    offers: Vec<Offer>,
    work: Option<&Work>,
    row: u64,
    deed: &Deed,
) -> Result<Step> {
    ensure!(row != 0, "choose a work first");
    let paused = work.and_then(|work| game.paused_work(work, &offers));
    if let Some(paused) = paused.filter(|paused| paused.row() == row) {
        return match deed {
            Deed::Act('.') => go_on(game, u32::MAX),
            Deed::Act('m') => go_on(game, SHORT),
            Deed::Act('x') => {
                let world = &mut game.mission.world;
                world.cancel_work().context("no work in progress")?;
                let (ko, en) = paused.job.name;
                game.tell(Message::new(
                    crate::view::marks::Tone::Plain,
                    &format!("작업을 포기했습니다: {ko}"),
                    &format!("Given up: {en}"),
                ));
                Ok(Step::Changed)
            }
            _ => bail!("no such action"),
        };
    }
    let offer = offers.into_iter().find(|offer| offer.row() == row);
    let offer = offer.context("this work is gone")?;
    if let Err(words) = offer.plan {
        return Err(refusal(words));
    }
    let (answer, short) = match deed {
        Deed::Act(key @ ('.' | 'm')) => {
            let short = *key == 'm';
            if let Some(step) = question(&offer.ask, short) {
                return Ok(step);
            }
            (Answer::None, short)
        }
        Deed::Text { field, text } => answer(&offer.ask, field, text)?,
        _ => bail!("no such action"),
    };
    let order = Order {
        answer,
        ..offer.order
    };
    let budget = if short { SHORT } else { u32::MAX };
    begin(game, offer.job.id, order, budget)
}

/// The text field for what a job asks. Its name keeps the ten minutes of M,
/// because the second call knows only the row and the field.
fn question(ask: &Ask, short: bool) -> Option<Step> {
    let field = |long, ten| if short { ten } else { long };
    match ask {
        Ask::Nothing => None,
        Ask::Text { limit, now } => {
            let limit = (*limit).min(TEXT_LIMIT);
            // A sign of BN can have line breaks, which no field takes.
            let mut text: String = now.chars().filter(|c| !c.is_control()).collect();
            let mut end = text.len().min(limit);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            Some(Step::Text {
                field: field("text", "text-short"),
                label: ("글", "Text"),
                text,
                limit,
            })
        }
        Ask::Amount { most } => Some(Step::Text {
            field: field("amount", "amount-short"),
            label: ("수량", "Amount"),
            text: most.to_string(),
            limit: 20,
        }),
    }
}

/// The answer that was typed, and whether the ten minutes were meant.
fn answer(ask: &Ask, field: &str, text: &str) -> Result<(Answer, bool)> {
    let (kind, short) = match field.strip_suffix("-short") {
        Some(kind) => (kind, true),
        None => (field, false),
    };
    let answer = match (ask, kind) {
        (Ask::Text { limit, .. }, "text") => {
            ensure!(text.len() <= *limit, "this text is too long");
            Answer::Text(text.into())
        }
        (Ask::Amount { most }, "amount") => {
            ensure!(
                !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()),
                "an amount has only digits"
            );
            let amount: u64 = text.parse().context("this amount is too large")?;
            ensure!((1..=*most).contains(&amount), "no such amount");
            Answer::Amount(amount)
        }
        _ => bail!("this work did not ask that"),
    };
    Ok((answer, short))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::tests::{assert_same, campaign, encode},
        controls::{
            panels::{
                bound_to,
                tests::{reload, replayed},
            },
            Mode,
        },
        mission::CampaignRules,
        view::{
            marks::{Shape, Tone},
            panels::{rows, ListPanel},
            screen::plain,
            Language,
        },
    };
    use crt_core::{work::Interruption, Direction, FieldKind, Wave};
    use unicode_width::UnicodeWidthStr;

    /// A job in no table, so that these tests need no rule of the core.
    static SAMPLE: Job = Job {
        id: "sample",
        wave: gates::W_WORKSITE_MENU,
        name: ("나무 베기", "Fell the tree"),
        ..Job::PLAIN
    };
    static FRAGILE: Job = Job {
        id: "fragile",
        interruption: Interruption::Restart,
        ..SAMPLE
    };

    fn game() -> Session<'static> {
        campaign(CampaignRules::default(), None)
    }

    fn words(ko: &str, en: &str) -> Words {
        Words::new(ko, en)
    }

    fn offer(job: &'static Job, target: Target, moves: u32) -> Offer {
        Offer {
            job,
            order: Order {
                worker: crt_core::work::Worker::Survivor,
                target,
                pick: String::new(),
                tool: None,
                answer: Answer::None,
            },
            label: None,
            ask: Ask::Nothing,
            plan: Ok(Plan { moves, note: None }),
        }
    }

    fn east(game: &Session) -> Point {
        let player = game.mission.world.player();
        player.neighbor(Direction::East).unwrap()
    }

    /// The text of the list with row `chosen` under the cursor, which must fit
    /// the screen.
    fn painted(list: &ListPanel, chosen: usize, cols: u16, height: u16) -> String {
        let mut list = list.clone();
        list.rows[chosen].selected = true;
        let lines: Vec<_> = rows(&list, cols, height)
            .iter()
            .map(|row| plain(&row.line))
            .collect();
        assert!(lines.len() <= usize::from(height), "{lines:#?}");
        for line in &lines {
            assert!(line.width() <= usize::from(cols), "{line:?}");
        }
        lines.join("\n")
    }

    /// A long text goes on in the next line.
    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    /// What: every kind of offer becomes a line with its name, place, state and
    /// the reason or the price, in both languages and at both screen sizes.
    /// Why: a new job must reach the player with no client code, and nothing of
    /// it may be cut off. How: hand-made offers of a job in no table.
    #[test]
    fn offers_are_listed_from_their_own_words_and_nothing_is_cut() {
        let game = game();
        let player = game.mission.world.player();
        let mut refused = offer(&SAMPLE, Target::Here, 0);
        refused.plan = Err(words(
            "필요한 도구가 손 닿는 곳에 없습니다.",
            "There is no tool for this in reach.",
        ));
        let mut counted = offer(&FRAGILE, Target::Square(east(&game)), 156_000);
        counted.label = Some(words("아주 긴 나무", "the very tall old oak"));
        counted.ask = Ask::Amount { most: 12 };
        counted.plan = Ok(Plan {
            moves: 156_000,
            note: Some(words("통나무 3개", "gives 3 logs")),
        });
        let at_once = offer(&SAMPLE, Target::Square(player), 0);
        let body = offer(&SAMPLE, Target::Corpse(0), 500);
        let offers = vec![refused, counted, at_once, body];
        let ids: Vec<_> = offers.iter().map(Offer::row).collect();
        for language in [Language::Ko, Language::En] {
            let tr = |ko, en| language.text(ko, en);
            let list = language.work_rows(&game, offers.clone(), None);
            assert_eq!(list.title, tr("주변 작업", "Nearby work"));
            // What can be done comes first.
            let order: Vec<_> = list.rows.iter().map(|row| row.id).collect();
            assert_eq!(order, [ids[1], ids[2], ids[3], ids[0]]);
            let name = tr("나무 베기", "Fell the tree");
            let label = tr("아주 긴 나무", "the very tall old oak");
            let first = &list.rows[0];
            assert_eq!(first.cells[0], format!("{name}: {label}"));
            assert!(first.cells[1].starts_with(tr("동쪽", "East")));
            assert_eq!(first.cells[2], "26m 00s");
            for part in [
                tr("시간 26m 00s", "time 26m 00s"),
                tr(
                    "멈추면 처음부터 다시 해야 합니다.",
                    "An interruption loses all progress.",
                ),
                tr("수량 1-12", "amount 1-12"),
                tr("통나무 3개", "gives 3 logs"),
            ] {
                assert!(first.detail.contains(part), "{part}: {}", first.detail);
            }
            assert!(list.rows[1].cells[1].starts_with(tr("발밑", "Underfoot")));
            assert_eq!(list.rows[1].cells[2], tr("즉시", "At once"));
            assert_eq!(list.rows[2].cells[1], tr("시체", "Corpse"));
            assert_eq!(list.rows[2].cells[2], "5.00s");
            let last = &list.rows[3];
            assert!(!last.enabled);
            assert_eq!(last.cells[1], tr("이 자리", "Here"));
            assert_eq!(last.cells[2], tr("불가", "No"));
            let actions: Vec<_> = list.actions.iter().map(|a| a.key).collect();
            assert_eq!(actions, [Some('.'), Some('m')]);
            // Only the square next to the survivor that can be worked on.
            assert_eq!(list.marks.len(), 1);
            assert_eq!(list.marks[0].at, east(&game));
            for (cols, height) in [(56, 21), (80, 24)] {
                for chosen in 0..list.rows.len() {
                    let frame = packed(&painted(&list, chosen, cols, height));
                    let row = &list.rows[chosen];
                    for text in row.cells[..1].iter().chain([&row.detail]) {
                        assert!(frame.contains(&packed(text)), "{text}: {frame}");
                    }
                }
            }
        }
    }

    /// What: an empty list says so and offers no action, and a long one keeps
    /// its last line and count. Why: nothing may be cut at 56 columns. How: no
    /// offers, then forty.
    #[test]
    fn an_empty_and_a_long_list_fit() {
        let game = game();
        for language in [Language::Ko, Language::En] {
            let empty = language.work_rows(&game, Vec::new(), None);
            assert!(empty.actions.is_empty());
            let title = language.text(
                "주변 작업: 할 수 있는 일이 없습니다",
                "Nearby work: nothing to do here",
            );
            assert_eq!(empty.title, title);
            let text = rows(&empty, 56, 21)
                .iter()
                .map(|row| plain(&row.line))
                .collect::<String>();
            assert!(text.contains(title), "{text}");
            let offers = (1..=40)
                .map(|n| offer(&SAMPLE, Target::Item(n), 100))
                .collect();
            let list = language.work_rows(&game, offers, None);
            assert_eq!(list.rows.len(), 40);
            let frame = painted(&list, 39, 56, 21);
            assert!(frame.contains("40/40"), "{frame}");
            assert!(frame.contains("Enter "), "{frame}");
        }
    }

    fn paused(game: &Session, line: &Offer) -> Work {
        let plan = line.plan.as_ref().unwrap();
        let mut work = Work::new(&game.mission.world, line.job, line.order.clone(), plan);
        work.worked = plan.moves * 2 / 5;
        work
    }

    /// What: the paused work stands first with its percent, can always be
    /// chosen, and the other lines warn that it may be lost. Why: it has to be
    /// open to Enter and X also when it cannot go on. How: a record of a job in
    /// no table, with its offer, without it, and on another floor.
    #[test]
    fn the_paused_work_leads_the_list_and_stays_open_to_give_up() {
        let game = game();
        let tree = offer(&SAMPLE, Target::Square(east(&game)), 156_000);
        let other = offer(&SAMPLE, Target::Here, 1000);
        let mut work = paused(&game, &tree);
        let offers = vec![other.clone(), tree.clone()];
        for language in [Language::Ko, Language::En] {
            let tr = |ko, en| language.text(ko, en);
            let list = language.work_rows(&game, offers.clone(), Some(&work));
            // One line for the tree, not two.
            assert_eq!(list.rows.len(), 2);
            assert_eq!(list.rows[0].id, tree.row());
            assert_eq!(list.rows[0].cells[2], "40%");
            assert_eq!(
                list.rows[0].detail,
                format!("{} 15m 36s", tr("남은 시간", "time left"))
            );
            let warning = tr(
                "도중에 멈추면 쉬던 작업은 사라집니다.",
                "If this stops early, the paused work is lost.",
            );
            assert!(list.rows[1].detail.contains(warning));
            let actions: Vec<_> = list.actions.iter().map(|a| a.key).collect();
            assert_eq!(actions, [Some('.'), Some('m'), Some('x')]);
            assert_eq!(list.marks[0].shape, Shape::Frame);
            assert_eq!(list.marks[0].tone, Tone::Warn);

            // Without the offer, the line stands alone with the reason.
            let list = language.work_rows(&game, vec![other.clone()], Some(&work));
            assert!(list.rows[0].enabled);
            let away = tr(
                "작업할 곳에서 떨어져 있습니다.",
                "You are away from this work.",
            );
            assert!(list.rows[0].detail.starts_with(away));
            for (cols, height) in [(56, 21), (80, 24)] {
                let frame = packed(&painted(&list, 0, cols, height));
                assert!(frame.contains(&packed(&list.rows[0].detail)), "{frame}");
            }
        }
        // A reason against the offer of the same work is the reason here.
        let mut blocked = tree.clone();
        blocked.plan = Err(words("막혔습니다.", "It is blocked."));
        let list = Language::En.work_rows(&game, vec![blocked], Some(&work));
        assert_eq!(list.rows.len(), 1);
        assert!(list.rows[0].enabled);
        assert!(list.rows[0].detail.starts_with("It is blocked."));

        work.zone = "elsewhere".into();
        let list = Language::En.work_rows(&game, offers, Some(&work));
        assert_eq!(list.rows.len(), 3);
        assert_eq!(list.rows[0].cells[1], "Another area");
        assert!(list.marks.iter().all(|mark| mark.shape != Shape::Frame));
    }

    /// What: the text field for an amount or a text, and what is accepted from
    /// it. Why: a replay calls the list without a screen, so it must check the
    /// answer itself. How: each limit of each ask.
    #[test]
    fn answers_are_checked_against_the_question() {
        let amount = Ask::Amount { most: 12 };
        assert_eq!(question(&Ask::Nothing, false), None);
        for (short, field) in [(false, "amount"), (true, "amount-short")] {
            assert_eq!(
                question(&amount, short),
                Some(Step::Text {
                    field,
                    label: ("수량", "Amount"),
                    text: "12".into(),
                    limit: 20,
                })
            );
        }
        assert_eq!(
            answer(&amount, "amount", "12").unwrap(),
            (Answer::Amount(12), false)
        );
        assert_eq!(
            answer(&amount, "amount-short", "1").unwrap(),
            (Answer::Amount(1), true)
        );
        for bad in ["", "0", "13", "+5", "1x", "99999999999999999999999"] {
            assert!(answer(&amount, "amount", bad).is_err(), "{bad}");
        }
        assert!(answer(&amount, "text", "1").is_err());
        assert!(answer(&Ask::Nothing, "amount", "1").is_err());
        // A sign with a line break opens without it and cut between letters.
        let ask = Ask::Text {
            limit: 7,
            now: "가\n나다".into(),
        };
        assert_eq!(
            question(&ask, true),
            Some(Step::Text {
                field: "text-short",
                label: ("글", "Text"),
                text: "가나".into(),
                limit: 7,
            })
        );
        assert_eq!(
            answer(&ask, "text", "abc").unwrap(),
            (Answer::Text("abc".into()), false)
        );
        assert!(answer(&ask, "text", "too long!").is_err());
    }

    fn report(moves: u32, end: WorkEnd) -> WorkReport {
        WorkReport {
            moves,
            said: Vec::new(),
            end,
        }
    }

    /// What: a refused or unknown line changes nothing, and a line with a
    /// question opens the field before anything starts. Why: BN refuses without
    /// taking time. How: `decide` with hand-made offers. A valid answer reaches
    /// the engine, which does not know this job.
    #[test]
    fn a_refusal_or_a_question_leaves_the_game_as_it_was() {
        let mut game = game();
        let untouched = encode(&game);
        let mut refused = offer(&SAMPLE, Target::Here, 0);
        refused.plan = Err(words("안 됩니다.", "You cannot."));
        let mut asked = offer(&SAMPLE, Target::Square(east(&game)), 100);
        asked.ask = Ask::Amount { most: 3 };
        let offers = vec![refused.clone(), asked.clone()];
        let act = Deed::Act('.');
        let mut try_row = |row, deed: &Deed| decide(&mut game, offers.clone(), None, row, deed);
        assert_eq!(
            try_row(refused.row(), &act)
                .unwrap_err()
                .downcast::<Words>()
                .unwrap(),
            words("안 됩니다.", "You cannot.")
        );
        for (row, deed) in [(0, &act), (7, &act), (asked.row(), &Deed::Act('x'))] {
            assert!(try_row(row, deed).is_err(), "{row} {deed:?}");
        }
        let step = try_row(asked.row(), &Deed::Act('m')).unwrap();
        assert!(matches!(
            step,
            Step::Text {
                field: "amount-short",
                ..
            }
        ));
        let typed = Deed::Text {
            field: "amount-short".into(),
            text: "2".into(),
        };
        let error = try_row(asked.row(), &typed).unwrap_err();
        assert_eq!(error.to_string(), "unknown job");
        assert!(encode(&game) == untouched);
    }

    /// What: a command of work takes over the world, reports, and closes the
    /// list after a disturbance. A stop without any change is a refusal. Why:
    /// only a change may be recorded, and the player must see an enemy. How:
    /// `run` with an act that changes the world and reports each end.
    #[test]
    fn a_command_of_work_is_reported_and_a_disturbance_closes_the_list() {
        let mut game = game();
        let at = east(&game);
        let target = Target::Square(at);
        let untouched = encode(&game);
        let stop = words("연료가 떨어졌습니다.", "The fuel ran out.");
        let error = run(&mut game, &SAMPLE, &target, |_| {
            Ok(report(0, WorkEnd::Stopped(stop.clone())))
        });
        assert_eq!(error.unwrap_err().downcast::<Words>().unwrap(), stop);
        assert!(encode(&game) == untouched);
        for (end, text, open) in [
            (WorkEnd::Spent, "Fell the tree 0%", true),
            (WorkEnd::Disturbed, "Interrupted: Fell the tree", false),
        ] {
            game.mode = Mode::Panel;
            let step = run(&mut game, &SAMPLE, &target, |world| {
                world.add_field(at, FieldKind::Smoke, 1)?;
                Ok(report(96, end.clone()))
            });
            assert_eq!(step.unwrap(), Step::Changed);
            assert_eq!(game.mode == Mode::Panel, open);
            let told = game.report.as_ref().unwrap();
            assert!(
                told.text(Language::En).starts_with(text),
                "{}",
                told.text(Language::En)
            );
        }
        assert!(encode(&game) != untouched);
    }

    /// What: the line about each end in both languages. The first words stay
    /// whole at 56 columns. Why: the screen cuts a long report. How: a job in
    /// no table, with and without sentences of its own.
    #[test]
    fn each_end_of_work_has_its_line() {
        let game = game();
        let world = &game.mission.world;
        let stop = words("연료가 떨어졌습니다.", "The fuel ran out.");
        for (end, ko, en) in [
            (
                WorkEnd::Finished,
                "끝냄: 나무 베기  24m 46s",
                "Done: Fell the tree  24m 46s",
            ),
            (
                WorkEnd::Spent,
                "나무 베기 0%   0.00s 남음",
                "Fell the tree 0%   0.00s left",
            ),
            (
                WorkEnd::Disturbed,
                "작업 중단: 나무 베기   처음부터 다시 해야 합니다.",
                "Interrupted: Fell the tree   You must start again.",
            ),
            (
                WorkEnd::Stopped(stop),
                "연료가 떨어졌습니다.",
                "The fuel ran out.",
            ),
        ] {
            let message = Message::of_work(world, &SAMPLE, &report(148_572, end));
            assert!(message.valid());
            assert_eq!(message.text(Language::Ko), ko);
            assert_eq!(message.text(Language::En), en);
            assert!(ko.width() <= 56 && en.width() <= 56);
        }
        let mut felled = report(100, WorkEnd::Finished);
        felled.said = vec![
            words("나무가 쓰러집니다.", "The tree falls."),
            words("조심하세요.", "Watch out."),
        ];
        let message = Message::of_work(world, &SAMPLE, &felled);
        assert_eq!(
            message.text(Language::En),
            "The tree falls. Watch out.  1.00s"
        );
        let tree = offer(&SAMPLE, Target::Here, 250);
        let mut work = paused(&game, &tree);
        work.worked = 249;
        let list = Language::En.work_rows(&game, vec![tree], Some(&work));
        assert_eq!(list.rows[0].cells[2], "99%");
    }

    /// What: the key `'` opens this list, and a campaign from before the wave
    /// has neither key, line, nor record. Why: released saves and campaigns
    /// replay unchanged. How: 0.208.0 and a campaign from before the waves.
    #[test]
    fn an_older_campaign_has_no_list_of_work() {
        assert_eq!(bound_to('\'').map(|list| list.id), Some("work"));
        let released = CampaignRules::Wave(Wave::of_release("0.208.0").unwrap());
        for rules in [released, CampaignRules::Levels] {
            let mut game = campaign(rules, None);
            let untouched = encode(&game);
            assert!(!(PANEL.available)(&game));
            assert!(game.open_panel("work").is_err());
            assert!(game.lists().all(|list| list.id != "work"));
            assert!(game.replay("{work:1:.}").is_err());
            let copy = replayed(&game);
            assert!(encode(&game) == untouched);
            assert_same(&game, &copy, "no record");
            assert_same(&game, &reload(&game), "reload");
        }
    }
}
