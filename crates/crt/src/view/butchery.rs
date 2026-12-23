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
        panels::{Deed, PanelDef, Step},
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
            let kept = deliberate.as_ref().is_some_and(|o| paused(game, o).is_some());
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
        "field_dress" => ("내장을 꺼내 부패를 늦춥니다.", "Removes organs to slow the rot."),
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
    let tool = game
        .mission
        .recipes()
        .and_then(|r| world.butcher_level(r).ok())
        .map(|level| match level {
            Some(quality) => format!("BUTCHER {quality}"),
            None => tr("발톱", "Claws").to_owned(),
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
        row.enabled = offer.plan.is_ok() || asks;
        row.detail = match &offer.plan {
            Ok(plan) => {
                let mut parts: Vec<String> = tool.iter().chain(&time).cloned().collect();
                parts.push(about(offer.job.id, language).to_owned());
                parts.extend(plan.note.as_ref().map(said));
                parts.join(" · ")
            }
            Err(why) if asks => format!(
                "{} Y {}",
                said(why),
                tr("그래도 해체", "Do it anyway")
            ),
            Err(why) => said(why),
        };
        list.rows.push(row);
        if chosen == Some(offer.row()) && offer.plan.is_ok() {
            list.action('.', tr("시작", "Start"));
        }
        if chosen == Some(offer.row()) && asks {
            if offer.plan.is_err() {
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
        bail!(why.clone());
    }
    let slot = entry.slot;
    let world = &mut game.mission.world;
    let died = world.corpses().find(|c| c.slot == slot).map(|c| c.died_at);
    let report = world.start_work(offer.job.id, offer.order, u32::MAX)?;
    let mut said = report.said;
    let mut tone = Tone::Good;
    match report.end {
        WorkEnd::Finished | WorkEnd::Spent => {}
        WorkEnd::Disturbed => {
            tone = Tone::Warn;
            said.push(Words::new("작업이 중단되었습니다.", "Your work is interrupted."));
        }
        WorkEnd::Stopped(why) => {
            tone = Tone::Warn;
            let there = world
                .corpses()
                .any(|c| c.slot == slot && Some(c.died_at) == died);
            if there {
                said.push(why);
            } else {
                world.cancel_work();
                said.push(Words::new("시체가 없습니다.", "There's no corpse to butcher!"));
            }
        }
    }
    if world.hp() == 0 {
        game.mission.phase = Phase::Dead;
    }
    let join = |pick: fn(&Words) -> &str| said.iter().map(pick).collect::<Vec<_>>().join(" ");
    let message = Message::new(tone, &join(|w| &w.ko), &join(|w| &w.en));
    game.tell(message);
    Ok(Step::Changed)
}
