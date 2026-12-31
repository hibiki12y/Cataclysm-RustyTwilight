//! The list of the ways to butcher the bodies in reach. Its rows are the jobs
//! of `world::lifecycle::butchery`; this file only shows and starts them.
use anyhow::{bail, Context, Result};
use crt_core::{
    work::{Offer, Target, Words, Work, WorkEnd, Worker},
    Combatant,
};

use super::{marks::Tone, panels::ListPanel, panels::PanelRow, Language, View};
use crate::{
    controls::{
        interrupt::Task,
        panels::{Deed, PanelDef, Step},
        rest::Look,
        PanelMenu, Session, TacticsMenu,
    },
    messages::Message,
    mission::Phase,
};

/// The jobs of the list, in the order of BN's menu.
const METHODS: [&str; 6] = [
    "butcher_quick",
    "butcher_full",
    "field_dress",
    "skin_body",
    "quarter_body",
    "dismember",
];

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "butchery",
    key: None,
    label: ("시체 해체", "Butcher a body"),
    available: |game| {
        let world = &game.mission.world;
        world.butchery_methods_enabled()
            && world.jobs_enabled()
            && !game.mission.phase.finished()
            && world.survivor().is_some()
    },
    open: |_| Step::Free,
    content: list,
    choose,
};

/// One row: the way to butcher one body.
struct Entry {
    slot: usize,
    shown: Offer,
    /// The order of the same method that accepts human remains.
    deliberate: Option<Offer>,
}

/// Whether at least one corpse in reach has a butchery offer (`#411`).
pub(crate) fn has_bodies(game: &Session) -> bool {
    !entries(game).is_empty()
}

fn entries(game: &Session) -> Vec<Entry> {
    let world = &game.mission.world;
    let mut rows = Vec::new();
    for body in TacticsMenu::bodies(world) {
        let offers = world.work_offers(Worker::Survivor, &Target::Corpse(body.slot));
        for method in METHODS {
            let of = |deliberate: bool| {
                offers
                    .iter()
                    .find(|o| o.job.id == method && o.order.pick.ends_with('!') == deliberate)
                    .cloned()
            };
            let Some(plain) = of(false) else { continue };
            let mut deliberate = of(true);
            let kept = deliberate
                .as_ref()
                .is_some_and(|o| paused(game, o).is_some());
            let shown = match deliberate.take() {
                Some(other) if kept => other,
                other => {
                    deliberate = other;
                    plain
                }
            };
            rows.push(Entry {
                slot: body.slot,
                shown,
                deliberate,
            });
        }
    }
    rows
}

/// The first row of a body, for the key on the list of bodies.
pub(crate) fn first_row(game: &Session, slot: usize) -> Option<u64> {
    let found = entries(game).into_iter().find(|e| e.slot == slot);
    found.map(|e| e.shown.row())
}

/// The kept record that this offer would go on with.
fn paused<'a>(game: &'a Session, offer: &Offer) -> Option<&'a Work> {
    let world = &game.mission.world;
    world.current_work().filter(|work| {
        work.zone == world.active_zone() && work.continues(offer.job.id, &offer.order)
    })
}

/// `m:ss`, above an hour `h:mm:ss`.
fn clock(moves: u32) -> String {
    let seconds = moves.div_ceil(100);
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// The world time that the offer takes now.
fn time(game: &Session, offer: &Offer) -> Option<String> {
    let world = &game.mission.world;
    let moves = match paused(game, offer) {
        Some(work) => world.work_time(work),
        None => {
            let plan = offer.plan.as_ref().ok()?;
            world.work_time(&Work::new(world, offer.job, offer.order.clone(), plan))
        }
    };
    moves.map(clock)
}

fn about(method: &str, language: Language) -> &'static str {
    let (ko, en) = match method {
        "butcher_quick" => ("일부만 챙기고 버립니다.", "Takes some and leaves the rest."),
        "butcher_full" => ("모든 것을 챙깁니다.", "Takes everything."),
        "field_dress" => (
            "내장을 꺼내 부패를 늦춥니다.",
            "Removes organs to slow the rot.",
        ),
        "skin_body" => ("가죽만 벗깁니다.", "Takes only the skin."),
        "quarter_body" => ("네 조각으로 나눕니다.", "Cuts it into four parts."),
        _ => ("되살아나지 못하게 토막 냅니다.", "Hacks it apart."),
    };
    language.text(ko, en)
}

pub(crate) fn list(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let said = |words: &Words| language.text(&words.ko, &words.en).to_owned();
    let mut list = ListPanel::new(PANEL.id, tr("시체 해체", "Butcher a body"));
    let butcher_q = language.named(world.map().catalog(), crt_core::Named::Quality, "BUTCHER");
    let tool = game
        .mission
        .recipes()
        .and_then(|r| world.butcher_level(r).ok())
        .map(|level| match level {
            Some(quality) => format!("{butcher_q} {quality}"),
            None if world.mutation_modifiers().butchering_quality > 0 => {
                tr("동물의 발톱", "Claws").to_owned()
            }
            None => tr("접어 둔 임플란트", "Retracted implant").to_owned(),
        });
    let view = View {
        language,
        color: false,
    };
    let rows = entries(game);
    let chosen = menu.row.or_else(|| rows.first().map(|e| e.shown.row()));
    for entry in &rows {
        let offer = &entry.shown;
        let Some(body) = world.corpses().find(|c| c.slot == entry.slot) else {
            continue;
        };
        let who = Combatant::Monster(body.monster.clone());
        let name = view.actor(&game.mission, &who).to_string();
        let at = body.position;
        let (ko, en) = offer.job.name;
        let time = time(game, offer);
        let resume = paused(game, offer).is_some();
        let time_cell = match &time {
            Some(time) if resume => format!("{} {time}", tr("계속", "Resume")),
            Some(time) => time.clone(),
            None => String::new(),
        };
        let cells = [
            language.text(ko, en).to_owned(),
            time_cell,
            format!("{name} ({},{})", at.x, at.y),
        ];
        let asks = entry.deliberate.as_ref().is_some_and(|d| d.plan.is_ok());
        let mut row = PanelRow::new(offer.row(), cells);
        // Paused work goes on without the checks of a new start.
        let starts = resume || offer.plan.is_ok();
        let asks = asks && !resume;
        row.enabled = starts || asks;
        let details = |note: Option<&Words>| {
            let mut parts: Vec<String> = tool.iter().chain(&time).cloned().collect();
            parts.push(about(offer.job.id, language).to_owned());
            parts.extend(note.map(said));
            parts.join(" · ")
        };
        row.detail = match &offer.plan {
            _ if resume => details(None),
            Ok(plan) => details(plan.note.as_ref()),
            Err(why) if asks => format!("{} Y {}", said(why), tr("그래도 해체", "Do it anyway")),
            Err(why) => said(why),
        };
        list.rows.push(row);
        if chosen == Some(offer.row()) && starts {
            list.action('.', tr("시작", "Start"));
        }
        if chosen == Some(offer.row()) && asks {
            if !starts {
                list.action('.', tr("시작", "Start"));
            }
            list.action('y', tr("그래도 해체", "Do it anyway"));
        }
    }
    if rows.is_empty() {
        list.title = tr(
            "시체 해체: 손 닿는 시체가 없습니다",
            "Butcher a body: no body in reach",
        )
        .to_owned();
    }
    list
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let entry = entries(game).into_iter().find(|e| e.shown.row() == row);
    let entry = entry.context("no such way to butcher")?;
    let offer = match deed {
        Deed::Act('.') => entry.shown,
        Deed::Act('y') => entry.deliberate.context("nothing to confirm")?,
        _ => bail!("no such action"),
    };
    if let Err(why) = &offer.plan {
        if paused(game, &offer).is_none() {
            bail!(why.clone());
        }
    }
    let slot = entry.slot;
    let look = Look::new(&game.mission.world);
    let world = &mut game.mission.world;
    let died = world.corpses().find(|c| c.slot == slot).map(|c| c.died_at);
    let report = world.start_work(offer.job.id, offer.order, u32::MAX)?;
    let mut said = report.said;
    let mut tone = Tone::Good;
    let disturbed = report.end == WorkEnd::Disturbed;
    let there = world
        .corpses()
        .any(|c| c.slot == slot && Some(c.died_at) == died);
    let why = match report.end {
        WorkEnd::Finished | WorkEnd::Spent => None,
        WorkEnd::Disturbed => Some(Words::new(
            "작업이 중단되었습니다.",
            "Your work is interrupted.",
        )),
        WorkEnd::Stopped(why) => Some(why),
    };
    if let Some(why) = why {
        tone = Tone::Warn;
        if there {
            said.push(why);
        } else {
            // The body can rise or rot under the knife. BN ends the work then.
            world.cancel_work();
            said.push(Words::new(
                "도축할 시체가 없습니다!",
                "There's no corpse to butcher!",
            ));
        }
    }
    if world.hp() == 0 {
        game.mission.phase = Phase::Dead;
    }
    let join = |pick: fn(&Words) -> &str| said.iter().map(pick).collect::<Vec<_>>().join(" ");
    let message = Message::new(tone, &join(|w| &w.ko), &join(|w| &w.en));
    game.tell(message);
    if disturbed {
        game.ask_about(&look, Task::Job);
    }
    Ok(Step::Changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{
            status::Status,
            tests::{assert_same, checkout, Table},
            Command,
        },
        mission::{CampaignRules, Mission, Start},
        view::snapshot::Snapshot,
    };
    use crt_core::{Point, Survivor};
    use serde_json::json;
    use unicode_width::UnicodeWidthStr;

    /// A campaign with a butcher knife and a dead zombie beside the survivor.
    fn game() -> Mission<'static> {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(42),
            survivor: Some(Survivor {
                strength: 20,
                melee: 10,
                ..Survivor::new(data)
            }),
            ..Default::default()
        };
        let mut mission = start.build(data, Some(maps)).unwrap();
        let world = &mut mission.world;
        let knife = data.item_kind("knife_butcher").unwrap();
        world.give_starting_item(knife).unwrap();
        let here = world.player();
        for (x, y) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let at = Point {
                x: here.x.wrapping_add_signed(x),
                y: here.y.wrapping_add_signed(y),
            };
            if world.spawn_monster(at, "mon_zombie").is_ok() {
                break;
            }
        }
        mission
    }

    /// Strike in all four directions until the zombie is dead.
    fn kill(game: &mut Session) {
        for _ in 0..200 {
            for key in ['d', 'a', 's', 'w'] {
                if game.mission.world.corpses().count() > 0 {
                    return;
                }
                let here = game.mission.world.player();
                let (x, y) = match key {
                    'd' => (1, 0),
                    'a' => (-1, 0),
                    's' => (0, 1),
                    _ => (0, -1),
                };
                let beside = Point {
                    x: here.x.wrapping_add_signed(x),
                    y: here.y.wrapping_add_signed(y),
                };
                let there = game.mission.world.monsters().iter();
                if there.into_iter().any(|m| m.position == beside) {
                    game.key(key).unwrap();
                }
            }
            if game.mission.world.corpses().count() == 0 {
                game.key('.').unwrap();
            }
        }
        panic!("the zombie lives");
    }

    /// No line may be cut off at the edge, and `shown` must be on the screen.
    fn check_frames(game: &Session, shown: impl Fn(Language) -> Vec<&'static str>) {
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(game, cols, rows);
                assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                for line in frame.lines() {
                    assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
                }
                let packed = |text: &str| text.split_whitespace().collect::<String>();
                for text in shown(language) {
                    assert!(packed(&frame).contains(&packed(text)), "{text}\n{frame}");
                }
            }
        }
    }

    /// What: paused work whose new start is refused. Why: BN asks the tool of
    /// one's own, light and morale only when the work begins. How: pause a
    /// dismembering, drop the knife beside, then go on from the list.
    #[test]
    fn paused_work_goes_on_when_a_new_start_is_refused() {
        let mut game = Session::new(game());
        kill(&mut game);
        let world = &mut game.mission.world;
        let slot = world.corpses().next().unwrap().slot;
        let offers = world.work_offers(Worker::Survivor, &Target::Corpse(slot));
        let offer = offers.into_iter().find(|o| o.job.id == "dismember");
        let order = offer.unwrap().order;
        world.start_work("dismember", order, 1_000).unwrap();
        let knife = world.instances().find(|i| i.position.is_none()).unwrap().id;
        let position = world.player();
        world.apply(crt_core::Action::Drop {
            id: knife,
            count: 1,
            position,
        });
        let mut rows = entries(&game).into_iter();
        let entry = rows.rfind(|e| e.shown.job.id == "dismember");
        let entry = entry.unwrap();
        assert!(entry.shown.plan.is_err(), "a new start must be refused");
        let row = entry.shown.row();
        game.open_panel(PANEL.id).unwrap();
        let shown = Snapshot::new(&game, Status::default(), Language::En)
            .list
            .unwrap();
        let line = shown.rows.iter().find(|r| r.id == row).unwrap();
        assert!(
            line.enabled && line.cells[1].starts_with("Resume"),
            "{line:?}"
        );
        choose(&mut game, row, &Deed::Act('.')).unwrap();
        assert!(game.mission.world.corpses().all(|c| c.slot != slot));
        assert!(game.mission.world.current_work().is_none());
    }

    /// What: a body that rises under the knife. Why: BN ends the work, and no
    /// paused record may stay for a body that is gone. How: wait until the
    /// zombie is about to rise, then cut it.
    #[test]
    fn work_on_a_body_that_rises_ends() {
        let mut game = Session::new(game());
        kill(&mut game);
        let world = &mut game.mission.world;
        let body = world.corpses().next().unwrap().clone();
        let wait = body.revive_at.unwrap() - world.elapsed_moves() - 500;
        world.advance_time(u32::try_from(wait).unwrap()).unwrap();
        let mut rows = entries(&game).into_iter();
        let entry = rows.rfind(|e| e.shown.job.id == "dismember");
        choose(&mut game, entry.unwrap().shown.row(), &Deed::Act('.')).unwrap();
        let world = &game.mission.world;
        assert_eq!(world.corpses().count(), 0, "the zombie did not rise");
        assert!(world.current_work().is_none());
    }

    /// What: the list of ways, by JSON commands alone. Why: it is the only way
    /// to butcher in a new game, and its action must be saved and replayed.
    /// How: open it, read both languages at both sizes, dismember (which needs
    /// no light), then replay the history. The checkpoint test
    /// `the_report_of_a_cut_survives_a_save` covers the save.
    #[test]
    fn a_way_to_butcher_is_listed_done_saved_and_replayed() {
        let initial = game();
        let mut game = Session::new(initial.clone());
        kill(&mut game);
        let mut table = Table::new(&game);
        let send = |table: &mut Table, command, game: &mut Session<'static>| {
            let command: Command = serde_json::from_value(command).unwrap();
            table.done(command, game);
        };
        let open = json!({"cmd": "panel", "id": "butchery"});
        send(&mut table, open, &mut game);
        check_frames(&game, |language| {
            let text = |ko, en| language.text(ko, en);
            vec![
                text("시체 해체", "Butcher a body"),
                text("빠른 도축", "Quick butchery"),
                text("완전한 도축", "Full butchery"),
                text("현장 손질", "Field dress"),
                text("가죽 벗기기", "Skin"),
                text("4등분", "Quarter"),
                text("절단", "Dismember"),
            ]
        });
        let list = Snapshot::new(&game, Status::default(), Language::En)
            .list
            .unwrap();
        let row = list.rows.iter().find(|r| r.cells[0] == "Dismember");
        let row = row.unwrap();
        assert!(row.enabled && !row.cells[1].is_empty(), "{row:?}");
        let before = game.mission.world.elapsed_moves();
        let choose = json!({"cmd": "choose", "panel": "butchery", "row": row.id,
            "action": "."});
        send(&mut table, choose, &mut game);
        assert_eq!(game.mission.world.corpses().count(), 0);
        assert!(game.mission.world.elapsed_moves() > before);
        check_frames(&game, |language| {
            vec![language.text("손 닿는 시체가 없습니다", "no body in reach")]
        });
        send(&mut table, json!({"cmd": "back"}), &mut game);
        let mut replay = Session::new(initial);
        replay.replay(game.commands()).unwrap();
        assert_same(&game, &replay, "replayed");
    }

    /// What: opening `butchery` with no corpses in reach logs BN's warning and
    /// leaves the player on the live map instead of opening an empty modal.
    /// Why: #411 showed an empty `Butcher a body: no body in reach` window.
    /// How: send `Command::Panel { id: "butchery" }` with no corpse nearby.
    #[test]
    fn opening_butchery_without_corpses_logs_and_stays_on_map() {
        let mut game = Session::new(game());
        let mut table = Table::new(&game);
        let open: Command =
            serde_json::from_value(json!({"cmd": "panel", "id": "butchery"})).unwrap();
        table.done(open, &mut game);
        assert_eq!(game.mode, crate::controls::Mode::Move);
        assert!(game.panel().is_none());
        let (_, entry) = game
            .history
            .rows()
            .last()
            .expect("empty butcher must log to history (#521)");
        assert_eq!(
            entry.message.text(Language::En),
            "There are no corpses here to butcher."
        );
        assert_eq!(
            entry.message.text(Language::Ko),
            "이곳에는 해체할 시체가 없습니다."
        );
        assert!(game.notice.is_some(), "empty butcher must set map notice");
    }
}
