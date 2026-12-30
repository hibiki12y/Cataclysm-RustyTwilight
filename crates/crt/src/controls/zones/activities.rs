//! The O menu in BN's handle_action.cpp::loot. The hotkey is a stable row
//! id, so removing a zone cannot redirect a delayed command to another job.
mod adjacent;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    work::{Answer, Ask, Offer, Order, Target, Words, Worker},
    World, ZoneSearch,
};

use crate::{
    controls::{
        homestead::work,
        panels::{After, Deed, Said, Step},
        PanelDef, PanelMenu, Session,
    },
    messages::Message,
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

pub(crate) const ACTIVITIES: PanelDef = PanelDef {
    id: "zone-activities",
    key: None,
    label: ("영역 행동", "Zone activities"),
    available: |game| {
        let world = &game.mission.world;
        game.mission.scenario_world()
            && (super::PANEL.available)(game)
            && world.jobs_enabled()
            && world.survivor().is_some()
            && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
    },
    open: |_| Step::Free,
    content,
    choose,
};

#[derive(Clone, Copy)]
enum Action {
    Job(&'static str),
    Fertilize,
    Remove,
    Repair,
}

struct Activity {
    key: char,
    zone: &'static str,
    action: Action,
    name: (&'static str, &'static str),
    about: (&'static str, &'static str),
}

const OPTIONS: &[Activity] = &[
    Activity {
        key: 'o',
        zone: "LOOT_UNSORTED",
        action: Action::Job("sort_loot"),
        name: ("물품 정리하기", "Sort out my loot"),
        about: (
            "미분류 영역의 물품을 근처의 알맞은 물품 영역으로 옮깁니다.",
            "Move items from Loot: Unsorted to matching loot zones nearby.",
        ),
    },
    Activity {
        key: 'f',
        zone: "FARM_PLOT",
        action: Action::Fertilize,
        name: ("텃밭에 비료 주기", "Fertilize plots"),
        about: (
            "손이 닿는 밭의 작물에 비료를 줍니다.",
            "Fertilize a growing plant in a farm plot within reach.",
        ),
    },
    Activity {
        key: 'c',
        zone: "CONSTRUCTION_BLUEPRINT",
        action: Action::Job("build_blueprint"),
        name: ("건축 일하기", "Construct plots"),
        about: (
            "근처 청사진 영역에서 건설합니다.",
            "Build the blueprints in nearby construction zones.",
        ),
    },
    Activity {
        key: 'm',
        zone: "FARM_PLOT",
        action: Action::Job("farm_plots"),
        name: ("농장 일하기", "Farm plots"),
        about: (
            "씨앗과 도구를 가져와 밭을 갈고 심고 수확합니다.",
            "Fetch seeds and tools, till, plant and harvest nearby plots.",
        ),
    },
    Activity {
        key: 'C',
        zone: "CHOP_TREES",
        action: Action::Job("multi_chop_trees"),
        name: ("벌목", "Chop trees"),
        about: (
            "도구를 가져와 벌목 영역의 나무를 벱니다.",
            "Fetch tools and fell trees in the designated zone.",
        ),
    },
    Activity {
        key: 'P',
        zone: "LOOT_WOOD",
        action: Action::Job("multi_chop_planks"),
        name: ("널빤지 제작", "Chop planks"),
        about: (
            "목재 영역의 통나무를 잘라 판자를 만듭니다.",
            "Saw the logs in wood loot zones into planks.",
        ),
    },
    Activity {
        key: 'v',
        zone: "VEHICLE_DECONSTRUCT",
        action: Action::Remove,
        name: ("차량 해체하기", "Deconstruct vehicle"),
        about: (
            "차량 해체 영역에서 손이 닿는 부품을 하나 떼어 냅니다.",
            "Remove a vehicle part within reach in a deconstruction zone.",
        ),
    },
    Activity {
        key: 'V',
        zone: "VEHICLE_REPAIR",
        action: Action::Repair,
        name: ("차량 수리하기", "Repair vehicle"),
        about: (
            "차량 수리 영역에서 손이 닿는 부품을 하나 수리합니다.",
            "Repair a vehicle part within reach in a repair zone.",
        ),
    },
    Activity {
        key: 'B',
        zone: "LOOT_CORPSE",
        action: Action::Job("multi_butcher"),
        name: ("시체 도축", "Butcher corpses"),
        about: (
            "도구를 가져와 시체 영역의 시체를 해체합니다.",
            "Fetch tools and butcher corpses in corpse loot zones.",
        ),
    },
    Activity {
        key: 'D',
        zone: "LOOT_CORPSE",
        action: Action::Job("multi_dissect"),
        name: ("시체 해부", "Dissect corpses"),
        about: (
            "도구를 가져와 시체 영역의 시체를 해부합니다.",
            "Fetch tools and dissect corpses in corpse loot zones.",
        ),
    },
    Activity {
        key: 'M',
        zone: "MINING",
        action: Action::Job("multi_mine"),
        name: ("영역 채굴", "Mine Area"),
        about: (
            "도구를 가져와 채굴 영역을 팝니다.",
            "Fetch tools and mine the designated zone.",
        ),
    },
];

enum Task {
    Work {
        job: &'static str,
        order: Order,
        ask: Ask,
        note: Option<Words>,
    },
    Vehicle {
        repair: bool,
        parts: Vec<(u32, usize)>,
    },
}

impl Activity {
    fn paused<'a>(&self, world: &'a World) -> Option<&'a Order> {
        let Action::Job(job) = self.action else {
            return None;
        };
        let active = world.current_work()?;
        (active.zone == world.active_zone()
            && active.job == job
            && active.order.worker == Worker::Survivor
            && active.order.target == Target::Here)
            .then_some(&active.order)
    }

    fn nearby(&self, world: &World) -> bool {
        let Some(here) = world.zone_square(world.player()) else {
            return false;
        };
        // A walking activity can take the survivor beyond the ten squares
        // that allow a new job. It must still be on its original floor.
        let mut search = ZoneSearch::new(&here);
        if self.paused(world).is_some() {
            search.range = 60;
        }
        world.loot_zone_near(self.zone, search, None)
    }

    fn task(&self, world: &World, offers: &[Offer]) -> Result<Task, Words> {
        let job = match self.action {
            Action::Job(job) => job,
            Action::Fertilize => return adjacent::fertilize(world),
            Action::Remove | Action::Repair => return adjacent::vehicle(world, self),
        };
        let offer = offers.iter().find(|o| o.job.id == job);
        if let Some(order) = self.paused(world) {
            // An unfinished walk is resumable even if the first item or tool
            // of a fresh job would no longer be on its starting square.
            let question = offer.filter(|_| order.answer == Answer::None);
            return Ok(Task::Work {
                job,
                order: order.clone(),
                ask: question.map_or(Ask::Nothing, |o| o.ask.clone()),
                note: question.and_then(|o| o.plan.as_ref().ok()?.note.clone()),
            });
        }
        let offer = offer.ok_or_else(|| {
            Words::new(
                "이 영역에서 할 수 있는 작업이 없습니다.",
                "There is nothing to do in this zone.",
            )
        })?;
        let plan = offer.plan.as_ref().map_err(Clone::clone)?;
        Ok(Task::Work {
            job,
            order: offer.order.clone(),
            ask: offer.ask.clone(),
            note: plan.note.clone(),
        })
    }
}

fn content(game: &Session, menu: &PanelMenu, lang: Language) -> ListPanel {
    let world = &game.mission.world;
    let mut list = ListPanel::new(ACTIVITIES.id, lang.text("행동을 택하세요:", "Pick action:"));
    let offers = std::cell::OnceCell::new();
    for activity in OPTIONS.iter().filter(|item| item.nearby(world)) {
        let name = lang.text(activity.name.0, activity.name.1);
        let mut row = PanelRow::new(
            u64::from(activity.key),
            [activity.key.to_string(), name.into()],
        );
        let offered = offers.get_or_init(|| world.work_offers(Worker::Survivor, &Target::Here));
        let task = activity.task(world, offered);
        match task {
            Ok(task) => {
                row.detail = lang.text(activity.about.0, activity.about.1).to_owned();
                if activity.paused(world).is_some() {
                    row.cells.push(lang.text("계속", "Resume").into());
                }
                if let Task::Work {
                    note: Some(note), ..
                } = task
                {
                    row.detail.push_str("  ");
                    row.detail.push_str(lang.text(&note.ko, &note.en));
                }
                if menu.row.map_or(list.rows.is_empty(), |id| id == row.id) {
                    list.action('.', lang.text("선택", "Select"));
                }
            }
            Err(why) => {
                row.enabled = false;
                row.detail = lang.text(&why.ko, &why.en).into();
            }
        }
        list.rows.push(row);
    }
    list.empty = Some(
        lang.text(
            "근처에 작업할 영역이 없습니다. Y로 영역 관리",
            "There is no compatible zone nearby. (Y: zones)",
        )
        .into(),
    );
    list
}

fn refused(why: &Words) -> anyhow::Error {
    Said(Message::new(Tone::Warn, &why.ko, &why.en)).into()
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let world = &game.mission.world;
    let option = OPTIONS
        .iter()
        .find(|item| u64::from(item.key) == row && item.nearby(world))
        .context("no such zone activity here")?;
    let offers = world.work_offers(Worker::Survivor, &Target::Here);
    match option.task(world, &offers).map_err(|why| refused(&why))? {
        Task::Vehicle { repair, parts } => {
            ensure!(*deed == Deed::Act('.'), "choose the vehicle work");
            adjacent::work_on_vehicle(game, repair, parts)?;
        }
        Task::Work {
            job,
            mut order,
            ask,
            ..
        } => {
            match (ask, deed) {
                (Ask::Nothing, Deed::Act('.')) => {}
                (Ask::Amount { .. }, Deed::Act('.')) => {
                    return Ok(Step::Text {
                        field: "fall",
                        label: ("나무가 쓰러질 방향 (1–9)", "Tree fall direction (1–9)"),
                        text: String::new(),
                        limit: 1,
                    })
                }
                (Ask::Amount { most }, Deed::Text { field, text }) if field == "fall" => {
                    let way = text.parse::<u64>()?;
                    ensure!(
                        text.len() == 1 && (1..=most).contains(&way),
                        "invalid direction"
                    );
                    order.answer = Answer::Amount(way);
                }
                _ => bail!("invalid zone activity choice"),
            }
            work::begin(game, job, order, u32::MAX).map_err(|error| {
                match error.downcast_ref::<Words>() {
                    Some(why) => refused(why),
                    None => error,
                }
            })?;
        }
    }
    Ok(Step::Then(After::Map))
}
