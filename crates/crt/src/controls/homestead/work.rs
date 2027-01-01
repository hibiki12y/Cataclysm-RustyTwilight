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
    interrupt::Task,
    panels::{Deed, PanelDef, Step, TEXT_LIMIT},
    rest::Look,
    Session,
};
use crate::messages::Message;

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "work",
    key: Some('\''),
    label: ("주변 작업", "Nearby work"),
    available: |game| open_to(game, game.mission.world.jobs_enabled()),
    open: |_| Step::Free,
    content: super::super::artifacts::work_content,
    choose,
};

/// Ten minutes, the most that one press of M spends. A command cannot be
/// stopped by a key, so this stands in for BN's pause key.
const SHORT: u32 = 600 * MOVES_PER_TURN;

/// Whether the list can open, in a game that has jobs or has none.
fn open_to(game: &Session, jobs: bool) -> bool {
    let world = &game.mission.world;
    jobs && world.in_wave(gates::W_WORKSITE_MENU)
        && !game.mission.phase.finished()
        && world.survivor().is_some()
        && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
}

/// Sets the row of paused work of another floor apart from the same work
/// offered here. [`Offer::row`] stays below it, and JSON still reads the sum.
const ELSEWHERE: u64 = 1 << 50;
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

/// The paused work as a line of the list.
pub(crate) struct Paused {
    pub row: u64,
    /// Its order has the tool that the work goes on with.
    pub line: Offer,
    /// The tool of the record is not offered any more, and another one is.
    other_tool: bool,
}

/// Go on with the paused work and keep the answer that it has.
/// `continue_work` also keeps the tool, so a new tool or a missing answer has
/// to go through `start_work`, which resumes the same work with them.
fn go_on(game: &mut Session, paused: &Paused, answer: Answer, budget: u32) -> Result<Step> {
    let Offer { job, order, .. } = &paused.line;
    if paused.other_tool || answer != Answer::None {
        let order = Order {
            answer,
            ..order.clone()
        };
        return begin(game, job.id, order, budget);
    }
    run(game, job, &order.target, |world| resume(world, budget))
}

/// A cut is lost as soon as time passes on anything else. Its start therefore
/// measures the whole salvage, even across questions and automatic retries.
/// Other jobs can wait in the backlog, so keep their command time.
fn resume(world: &mut World, budget: u32) -> Result<WorkReport> {
    let cut = world
        .current_work()
        .filter(|work| matches!(work.job.as_str(), "cut_up" | "cut_up_all"))
        .map(|work| work.started);
    let mut report = world.continue_work(budget)?;
    if let Some(start) = cut.filter(|_| report.end == WorkEnd::Finished) {
        report.moves = u32::try_from(world.elapsed_moves() - start).unwrap_or(u32::MAX);
    }
    Ok(report)
}

fn ground<'a>(world: &'a World, p: Point) -> Option<(&'a str, Option<&'a str>)> {
    let cell = world.map().at(p)?;
    let furniture = cell.furniture.as_ref().map(|f| f.id.as_str());
    Some((cell.terrain.id.as_str(), furniture))
}

/// Work on a copy of the world, keep the stairs and region exits open, and
/// report what happened. Something that disturbs it leaves a question.
fn run(
    game: &mut Session,
    job: &'static Job,
    target: &Target,
    act: impl FnOnce(&mut World) -> Result<WorkReport>,
) -> Result<Step> {
    let look = Look::new(&game.mission.world);
    if carry_out(game, job, target, act)? {
        game.ask_about(&look, Task::Job);
    }
    Ok(Step::Changed)
}

/// The work of [`run`]. It is true if something disturbed the survivor.
fn carry_out(
    game: &mut Session,
    job: &'static Job,
    target: &Target,
    act: impl FnOnce(&mut World) -> Result<WorkReport>,
) -> Result<bool> {
    let before = &game.mission.world;
    let mut next = before.clone();
    let report = act(&mut next)?;
    // Only a change may be recorded. A job can hurt or kill without taking
    // any time.
    if report.moves == 0
        && next.hp() == before.hp()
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
    Ok(disturbed && alive)
}

/// Go on with the paused work, for the question that stopped it. True if
/// something disturbed it again.
pub(crate) fn proceed(game: &mut Session) -> Result<bool> {
    let work = game.mission.world.current_work();
    let work = work.context("no paused work")?.clone();
    let job = Job::named(&work.job).context("unknown job")?;
    let act = |world: &mut World| resume(world, u32::MAX);
    carry_out(game, job, &work.order.target, act)
}

impl Session<'_> {
    /// The paused work as a line of the list, with the reason when it cannot
    /// go on. `offers` are those of the menu.
    pub(crate) fn paused_work(&self, work: &Work, offers: &[Offer]) -> Option<Paused> {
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
        let mut row = line.row();
        let mut other_tool = false;
        if work.zone != self.mission.world.active_zone() {
            line.plan = Err(away());
            row |= ELSEWHERE;
        } else {
            // The offer with the same tool, unless only another one can do it.
            let same = offers
                .iter()
                .filter(|offer| work.continues(offer.job.id, &offer.order))
                .min_by_key(|offer| (offer.plan.is_err(), offer.row() != row));
            match same {
                Some(offer) => {
                    line.label.clone_from(&offer.label);
                    if let Err(words) = &offer.plan {
                        line.plan = Err(words.clone());
                    } else if matches!(job.id, "cut_up" | "cut_up_all") {
                        // The offer names the materials without a tool again.
                        line.plan = offer.plan.clone().map(|plan| Plan {
                            moves: work.remaining(),
                            note: plan.note,
                        });
                    }
                    // A BN save may lack the answer. Ask for it now.
                    if work.order.answer == Answer::None {
                        line.ask = offer.ask.clone();
                    }
                    let tool = offer.order.tool;
                    if work.order.tool.is_some() && tool.is_some() && tool != work.order.tool {
                        line.order.tool = tool;
                        other_tool = true;
                    }
                }
                None => line.plan = Err(away()),
            }
        }
        Some(Paused {
            row,
            line,
            other_tool,
        })
    }
}

/// Hide equipped gear and the unlabeled single-target batch kept for
/// older recordings. Both remain addressable by their original row ids.
pub(crate) fn nearby_menu_offers(world: &World) -> Vec<Offer> {
    world
        .nearby_offers()
        .into_iter()
        .filter(|offer| match offer.job.id {
            "cut_up_all" => offer.label.is_some(),
            "cut_up" => !matches!(
                offer.order.target,
                Target::Item(id) if world.instance(id).is_some_and(|it| it.equipped)
            ),
            _ => true,
        })
        .collect()
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    // The work list groups identical tools, but fireplace examination can
    // select a charged copy behind an empty one. Recheck it during replay.
    if let Deed::Square(at) = *deed {
        let offer = game
            .mission
            .world
            .fireplace_ignition(at)
            .filter(|o| o.row() == row && o.plan.is_ok())
            .context("that firestarter is no longer available")?;
        game.report_fireplace_attempt(&offer)?;
        return begin(game, offer.job.id, offer.order, u32::MAX);
    }
    let mut offers = game.mission.world.nearby_offers();
    if let Some(at) = offers
        .iter()
        .find(|o| o.row() == row && o.plan.is_err() && matches!(o.job.id, "climb_down" | "leap"))
        .and_then(|o| match o.order.target {
            Target::Square(at) => Some(at),
            _ => None,
        })
    {
        game.mission.prepare_ledge_below(at)?;
        offers = game.mission.world.nearby_offers();
    }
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
    if let Some(paused) = paused.filter(|paused| paused.row == row) {
        return match deed {
            Deed::Act(key @ ('.' | 'm')) => {
                let short = *key == 'm';
                if let Some(step) = question(&paused.line.ask, short) {
                    return Ok(step);
                }
                let budget = if short { SHORT } else { u32::MAX };
                go_on(game, &paused, Answer::None, budget)
            }
            Deed::Text { field, text } => {
                let (answer, short) = answer(&paused.line.ask, field, text)?;
                let budget = if short { SHORT } else { u32::MAX };
                go_on(game, &paused, answer, budget)
            }
            Deed::Act('x') => {
                let world = &mut game.mission.world;
                world.cancel_work().context("no work in progress")?;
                let (ko, en) = paused.line.job.name;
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
    if offer.job.id == "artifact_analyzer" {
        return match deed {
            Deed::Act('.') => Ok(Step::Page(
                offer.order.pick.parse().context("no such artifact")?,
            )),
            _ => bail!("no such action"),
        };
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
    use crt_core::{work::Interruption, BodyPart, Direction, FieldKind, Wave};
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

    /// Two items to cut underfoot and a metal saw in the pack.
    fn salvage_game(items: [&str; 2]) -> (Session<'static>, [u64; 2]) {
        use crt_core::{Action, MapSpec, Survivor};

        let mut game = game();
        let catalog = game.mission.world.map().catalog();
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": ["..."], "fill_ter": "t_floor"
        }))
        .unwrap();
        let here = Point { x: 1, y: 0 };
        let mut world = World::new(spec.build(catalog).unwrap(), here).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(catalog)).unwrap();
        let [first, second, _] = [items[0], items[1], "hacksaw"].map(|id| {
            world
                .give_starting_item(catalog.item_kind(id).unwrap())
                .unwrap()
        });
        for id in [first, second] {
            world.apply(Action::Drop {
                id,
                count: 1,
                position: here,
            });
        }
        game.mission.world = world;
        (game, [first, second])
    }

    /// Compare the list, detail and pause report with the actual time of
    /// both cuts. The 12 kg plate slows work by hand to 99 moves per turn,
    /// so it takes 36364 moves and the lighter scraper still takes 1740.
    #[test]
    fn salvage_time_includes_the_queue_in_both_languages() {
        for (item, time, left, moves) in [
            ("sheet", "19.71s", "18.71s", 1971),
            ("steel_plate", "6m 22s", "6m 21s", 38104),
        ] {
            let (mut game, _) = salvage_game([item, "honey_scraper"]);
            let batch = game
                .mission
                .world
                .nearby_offers()
                .into_iter()
                .find(|o| o.job.id == "cut_up_all")
                .unwrap();
            for language in [Language::Ko, Language::En] {
                let list = language.work_list(&game);
                let row = list.rows.iter().find(|r| r.id == batch.row()).unwrap();
                assert_eq!(row.cells[2], time);
                assert!(row.detail.contains(time), "{}", row.detail);
                assert!(
                    !row.detail.contains(language.text("모두 ", "in all.")),
                    "{}",
                    row.detail
                );
            }
            let report = game
                .mission
                .world
                .start_work(batch.job.id, batch.order.clone(), 100)
                .unwrap();
            let message = Message::of_work(&game.mission.world, batch.job, &report);
            for language in [Language::Ko, Language::En] {
                let list = language.work_list(&game);
                assert_eq!(list.rows[0].id, batch.row());
                assert!(
                    list.rows[0].detail.contains(left),
                    "{}",
                    list.rows[0].detail
                );
                assert!(
                    message.text(language).contains(left),
                    "{}",
                    message.text(language)
                );
            }
            let rest = game.mission.world.continue_work(u32::MAX).unwrap();
            assert_eq!(rest.moves + report.moves, moves);
        }
    }

    /// An old batch command can name a pile for which the menu now offers
    /// just one cut. Drop the only edge first and replay the hidden row.
    #[test]
    fn a_recorded_salvage_batch_can_outlive_its_menu_row() {
        let (mut game, [scraper, sheet]) = salvage_game(["honey_scraper", "sheet"]);
        let world = &game.mission.world;
        let row = world
            .nearby_offers()
            .into_iter()
            .find(|o| o.job.id == "cut_up_all")
            .unwrap()
            .row();
        assert!(nearby_menu_offers(world).iter().all(|o| o.row() != row));
        choose(&mut game, row, &Deed::Act('.')).unwrap();
        assert!(game.mission.world.instance(scraper).is_none());
        assert!(game.mission.world.instance(sheet).is_some());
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
                    "멈추면 바로 이어서 하지 않는 한 처음부터 다시 해야 합니다.",
                    "If interrupted, go on at once or start over.",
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

    /// A paused cut must still name the materials without a tool in reach. Check the selected row for a single item and a remaining pile.
    #[test]
    fn paused_salvage_shows_the_updated_yield() {
        let game = game();
        for (job, target) in [
            ("cut_up", Target::Item(1)),
            ("cut_up_all", Target::Square(game.mission.world.player())),
        ] {
            let mut cut = offer(Job::named(job).unwrap(), target, 1300);
            let work = paused(&game, &cut);
            cut.plan.as_mut().unwrap().note = Some(words("도구가 부족합니다.", "Missing tools."));
            for language in [Language::Ko, Language::En] {
                let list = language.work_rows(&game, vec![cut.clone()], Some(&work));
                let row = &list.rows[0];
                assert_eq!(row.cells[2], "40%");
                assert!(row
                    .detail
                    .contains(language.text("도구가 부족합니다.", "Missing tools.")));
            }
        }
    }

    /// What: a rest from work that starts over says that the work must go on
    /// at once, and other work says nothing. Why: the line told that the
    /// progress was already gone, but the player can still go on. How: pause
    /// one job of each kind and read the first row of the list.
    #[test]
    fn a_rest_from_fragile_work_tells_how_to_keep_the_progress() {
        let game = game();
        for (job, warned) in [(&FRAGILE, true), (&SAMPLE, false)] {
            let line = offer(job, Target::Here, 1000);
            let work = paused(&game, &line);
            for (language, text) in [
                (Language::En, "Go on now, or the progress is lost."),
                (Language::Ko, "바로 이어서 하지 않으면 진행도가 사라집니다."),
            ] {
                let list = language.work_rows(&game, vec![line.clone()], Some(&work));
                let shown = painted(&list, 0, 100, 30);
                assert_eq!(packed(&shown).contains(&packed(text)), warned, "{shown}");
            }
        }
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
                "완료: 나무 베기  24m 46s",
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

    /// What: paused work whose tool is not offered any more goes on with the
    /// tool that is, and asks for an answer that it lacks. Why: the engine
    /// keeps tool and answer in `continue_work`, so the player could only give
    /// the work up. How: hand-made offers. `start_work` does not know this job,
    /// and `continue_work` finds no work in this world, so the error says which
    /// call was made.
    #[test]
    fn paused_work_takes_a_new_tool_and_a_missing_answer() {
        let mut game = game();
        let mut old = offer(&SAMPLE, Target::Here, 1000);
        old.order.tool = Some(1);
        let work = paused(&game, &old);
        let row = old.row();
        let mut new = old.clone();
        new.order.tool = Some(2);
        let said = |game: &mut Session, offers: &[Offer], deed: &Deed| {
            decide(game, offers.to_vec(), Some(&work), row, deed).map_err(|error| error.to_string())
        };
        for key in ['.', 'm'] {
            let act = Deed::Act(key);
            let same = said(&mut game, &[new.clone(), old.clone()], &act);
            assert_eq!(same, Err("no work in progress".into()));
            let other = said(&mut game, &[new.clone()], &act);
            assert_eq!(other, Err("unknown job".into()));
        }
        // The old tool is still here, but only the other one can do it.
        let mut blunt = old.clone();
        blunt.plan = Err(words("날이 무딥니다.", "It is blunt."));
        let other = said(&mut game, &[blunt, new], &Deed::Act('.'));
        assert_eq!(other, Err("unknown job".into()));

        let mut asked = old.clone();
        asked.ask = Ask::Amount { most: 3 };
        let step = said(&mut game, &[asked.clone()], &Deed::Act('m'));
        assert!(matches!(
            step,
            Ok(Step::Text {
                field: "amount-short",
                ..
            })
        ));
        let typed = |text: &str| Deed::Text {
            field: "amount".into(),
            text: text.into(),
        };
        let too_much = said(&mut game, &[asked.clone()], &typed("4"));
        assert_eq!(too_much, Err("no such amount".into()));
        let answered = said(&mut game, &[asked.clone()], &typed("2"));
        assert_eq!(answered, Err("unknown job".into()));
        let list = Language::En.work_rows(&game, vec![asked], Some(&work));
        assert!(list.rows[0].detail.contains("amount 1-3"));
    }

    /// What: work paused on another floor and the same work offered here are
    /// two rows, and each can be chosen. Why: with one id the local line could
    /// not be chosen and the cursor could not pass it. How: the same offer as
    /// the record, which is of another floor.
    #[test]
    fn paused_work_of_another_floor_has_a_row_of_its_own() {
        let mut game = game();
        let tree = offer(&SAMPLE, Target::Here, 1000);
        let mut work = paused(&game, &tree);
        work.zone = "elsewhere".into();
        let list = Language::En.work_rows(&game, vec![tree.clone()], Some(&work));
        let ids: Vec<_> = list.rows.iter().map(|row| row.id).collect();
        assert_eq!(ids.len(), 2);
        assert_eq!(ids[1], tree.row());
        assert_ne!(ids[0], tree.row());
        // Every JSON client reads it without loss.
        assert!(ids[0] < 1 << 53);
        for (row, key, error) in [
            (ids[1], '.', "unknown job"),
            (ids[1], 'x', "no such action"),
            (ids[0], '.', "no work in progress"),
            (ids[0], 'x', "no work in progress"),
        ] {
            let offers = vec![tree.clone()];
            let step = decide(&mut game, offers, Some(&work), row, &Deed::Act(key));
            assert_eq!(step.unwrap_err().to_string(), error, "{row} {key}");
        }
    }

    /// What: work that hurts or kills without taking any time is kept. Why: a
    /// refusal would undo the death, as often as the player likes. How: acts
    /// that injure the survivor and report no moves.
    #[test]
    fn a_death_that_takes_no_time_is_not_undone() {
        for damage in [1, u16::MAX] {
            let mut game = game();
            let target = Target::Here;
            let hp = game.mission.world.hp();
            let step = run(&mut game, &SAMPLE, &target, |world| {
                world.injure(BodyPart::Torso, damage)?;
                Ok(report(0, WorkEnd::Disturbed))
            });
            assert_eq!(step.unwrap(), Step::Changed);
            assert!(game.mission.world.hp() < hp);
            assert_eq!(game.mission.world.hp() == 0, damage == u16::MAX);
        }
    }

    /// What: paused work that cannot resume is said to be lost by any other
    /// line, also by one that is done at once. Why: the engine never gives it
    /// back. How: a paused job with `Restart` and two other lines.
    #[test]
    fn a_job_that_cannot_resume_is_lost_by_any_other_work() {
        let game = game();
        let fragile = offer(&FRAGILE, Target::Square(east(&game)), 1000);
        let work = paused(&game, &fragile);
        let others = vec![
            offer(&SAMPLE, Target::Here, 0),
            offer(&SAMPLE, Target::Corpse(0), 500),
            fragile,
        ];
        let list = Language::En.work_rows(&game, others, Some(&work));
        assert_eq!(list.rows.len(), 3);
        for row in &list.rows[1..] {
            let lost = "Starting this loses the paused work.";
            assert!(row.detail.contains(lost), "{}", row.detail);
        }
    }

    /// What: a detail with all its parts is shown whole. Why: the note of the
    /// job, its price or its danger, was cut off behind the warnings. How: a
    /// job that cannot resume, with a tool, an amount and a long note, while
    /// such a job is paused, in both languages and at both sizes.
    #[test]
    fn a_full_detail_is_not_cut() {
        let game = game();
        let item = game.mission.world.instances().next().unwrap().id;
        let paused_line = offer(&FRAGILE, Target::Square(east(&game)), 1000);
        let work = paused(&game, &paused_line);
        let mut full = offer(&FRAGILE, Target::Here, 156_000);
        full.order.tool = Some(item);
        full.ask = Ask::Amount { most: 12 };
        let note = words(
            "지금 실력으로는 불을 붙이는 데 약 5분 걸립니다. 설치하지 않은 화로가 있어 불이 번질 수 있습니다.",
            "At your skill level, it will take around 5 minutes to light a fire. \
             The brazier here is not set up. The fire can spread.",
        );
        full.plan = Ok(Plan {
            moves: 156_000,
            note: Some(note.clone()),
        });
        for language in [Language::Ko, Language::En] {
            let list = language.work_rows(&game, vec![full.clone()], Some(&work));
            let detail = &list.rows[1].detail;
            let note = language.text(&note.ko, &note.en);
            let warning = language.text("쉬던 작업", "paused work");
            assert!(detail.find(note).unwrap() < detail.find(warning).unwrap());
            for (cols, height) in [(56, 21), (80, 24)] {
                let frame = packed(&painted(&list, 1, cols, height));
                assert!(frame.contains(&packed(detail)), "{detail}: {frame}");
            }
        }
    }

    /// What: the key `'` opens this list, and a campaign from before the wave
    /// has neither key, line, nor record. Why: released saves and campaigns
    /// replay unchanged. How: 0.208.0 and a campaign from before the waves.
    #[test]
    fn an_older_campaign_has_no_list_of_work() {
        assert_eq!(bound_to('\'').map(|list| list.id), Some("work"));
        assert!(open_to(&game(), true));
        let released = |version| CampaignRules::Wave(Wave::of_release(version).unwrap());
        for rules in [
            released("0.209.0"),
            released("0.208.0"),
            CampaignRules::Levels,
        ] {
            let mut game = campaign(rules, None);
            let untouched = encode(&game);
            assert!(!(PANEL.available)(&game));
            // The wave closes it, not only the lack of a job.
            assert!(!open_to(&game, true));
            assert!(game.open_panel("work").is_err());
            assert!(game.lists().all(|list| list.id != "work"));
            assert!(game.replay("{work:1:.}").is_err());
            let copy = replayed(&game);
            assert!(encode(&game) == untouched);
            assert_same(&game, &copy, "no record");
            assert_same(&game, &reload(&game), "reload");
        }
    }

    fn carry_cell(rules: CampaignRules) -> Session<'static> {
        let (data, maps) = crate::client::tests::checkout();
        let start = crate::mission::Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            shelter_item: Some("light_battery_cell"),
            survivor: Some(crt_core::Survivor::new(data)),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        game.replay(",12.").unwrap();
        assert_eq!(game.mission.world.battery(12).unwrap().charges, 0);
        game
    }

    /// The old row ID used to charge a bare cell in the shelter. Check the
    /// live list and a direct replay so a hidden row cannot still run.
    #[test]
    fn nearby_work_cannot_crank_a_loose_cell() {
        let mut game = carry_cell(CampaignRules::default());
        game.key('\'').unwrap();
        assert_eq!(game.mode, Mode::Panel);
        for lang in [Language::En, Language::Ko] {
            let list = lang.work_list(&game);
            let crank = lang.text("손 발전기", "Hand crank");
            assert!(list.rows.iter().all(|r| !r.cells[0].contains(crank)));
        }
        game.cancel();
        let before = encode(&game);
        let err = game.replay("{work:250800573733984:m}").unwrap_err();
        assert!(format!("{err:#}").contains("this work is gone"), "{err:#}");
        assert!(before == encode(&game));
    }

    /// A pre-fix campaign owns its original charging rules. Pause after
    /// ten minutes, save, resume through the same row and replay both turns.
    #[test]
    fn older_hand_crank_work_replays_and_resumes_on_the_loose_cell() {
        let mut game = carry_cell(CampaignRules::of_release("0.275.0").unwrap());
        let action = "{work:250800573733984:m}";
        game.replay(action).unwrap();
        assert_eq!(game.mission.world.elapsed_moves(), 60_100);
        assert_eq!(game.mission.world.battery(12).unwrap().charges, 4);
        let mut copy = reload(&game);
        assert_same(&game, &copy, "paused hand crank");
        copy.replay(action).unwrap();
        assert_eq!(copy.mission.world.battery(12).unwrap().charges, 8);
        assert_same(&copy, &replayed(&copy), "resumed hand crank");
    }

    /// What: replaying a recorded `climb_down` (or `leap`) action from a
    /// window without having opened the ledge menu first must prepare the
    /// unvisited lower floor before evaluating the offer plan.
    /// Why: reproduces #478 (`foodplace` seed 77, `6o8o88`, climb down).
    #[test]
    fn recorded_climb_down_replays_without_opening_ledge_menu() {
        let (data, maps) = crate::client::tests::checkout();
        let character = crt_core::character::CharacterOptions {
            scenario: "foodplace".into(),
            profession: "unemployed".into(),
            location: Some("sloc_restaraunt_foodplace_break_room".into()),
            map_start: true,
            ..Default::default()
        };
        let start = crate::mission::Start {
            campaign: true,
            scenario_world: true,
            seed: Some(77),
            character: Some(&character),
            survivor: Some(crt_core::Survivor::new(data)),
            combat: true,
            ranged: true,
            unpacked: true,
            injury_start: Some(crate::mission::InjuryStart::default()),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        game.replay("6o8o88").unwrap();
        assert_eq!(game.mission.world.elevation(), 1);
        assert_eq!(game.mission.world.visited_zones().count(), 1);
        let row = game
            .mission
            .world
            .nearby_offers()
            .into_iter()
            .find(|o| o.job.id == "climb_down")
            .expect("climb_down offer in window");
        assert!(row.plan.is_err(), "unvisited floor should start unready");
        let work_row = row.row();
        game.replay(&format!("{{work:{work_row}:.}}")).unwrap();
        assert_eq!(game.mission.world.elevation(), 0);
        assert!(game.mission.world.visited_zones().count() > 1);
        assert_same(&game, &reload(&game), "reload after climb_down replay");
    }
}
