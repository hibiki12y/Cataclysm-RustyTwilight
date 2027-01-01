//! Apply a carried tool as in BN: ask for a square or an item, then start the
//! job of the work engine with this very tool. The work list offers the same
//! jobs by place; here the player starts from the tool.
//!
//! The rows stand in the use menu. A row names the action and the tool, so a
//! replay can decide from the row alone.

mod autoclave;
mod cooker;
mod grids;
mod guns;
mod purifier;
mod remote;
mod robots;
mod screens;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    work::{Answer, Ask, Offer, Order, Target, Words, Worker},
    Direction, Item, Point, ToolUse, World, TOOL_ACTIONS,
};

use screens::{Page, Pick, Screen};

use super::{
    homestead,
    panels::{After, Deed, Said, Step},
    uses::PANEL,
    PanelMenu, Session,
};
use crate::{
    messages::Message,
    view::{
        devices,
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

/// Sets the rows of this file apart in the use menu: above the rows of the
/// plain uses, below those of the item action menu and the gear.
const TAG: u64 = 1 << 49;
const ACTION_SHIFT: u64 = 40;
const ACTION_LIMIT: u64 = 1 << (49 - ACTION_SHIFT);
/// The low bits stay 0, because the gear reads them as the place of its entry.
const TOOL_SHIFT: u64 = 6;
const TOOL_LIMIT: u64 = 1 << (ACTION_SHIFT - TOOL_SHIFT);
/// The pages that list the items for a tool. `gadget_uses` has the pages
/// below this one, so it is the last number that fits.
pub(crate) const ITEM_PAGE: u64 = 15 << 60;
const PAGE_ACTION_SHIFT: u64 = 52;
const PAGE_TOOL_SHIFT: u64 = 28;
const PAGE_LIMIT: u64 = 1 << PAGE_TOOL_SHIFT;

type Text = (&'static str, &'static str);

/// How BN asks for the square of a tool.
struct Site {
    question: Text,
    /// What BN says when no square around fits. Without it BN always asks. With
    /// it the only fitting square is taken without a question.
    none: Option<Text>,
    /// The answer to a square that does not fit, and to the own square.
    wrong: Text,
    own: &'static [Text],
}

/// What a tool works on.
enum Aim {
    Site(Site),
    /// The square under the survivor, with a square for the spoil.
    Dig {
        refused: Text,
    },
    /// A device that acts at once, without a job.
    Device,
    /// Menus of its own.
    Screen(Screen),
    /// The charger with the cell that it fills.
    Crank,
    /// An item in reach.
    Item {
        question: Text,
        none: Text,
    },
}

struct Tool {
    action: &'static str,
    job: &'static str,
    /// BN's name in `data/json/item_actions.json`.
    name: Text,
    aim: Aim,
}

const CUT: Site = Site {
    question: ("어디에 있는 금속에 작업합니까?", "Cut up metal where?"),
    none: Some((
        "잘라낼 금속이 없습니다.",
        "There is no metal to cut up nearby.",
    )),
    wrong: ("그건 절단할 수 없습니다.", "You can't cut that."),
    own: &[("왜 그런 짓을 하는거야?", "Why would you do that?")],
};
const PRY: Site = Site {
    question: ("어느 문을 비틀어 엽니까?", "Pry where?"),
    none: Some((
        "비틀어 열 것이 없습니다.",
        "There is nothing to pry nearby.",
    )),
    wrong: ("대상을 비틀어 열 수 없습니다.", "You can't pry that."),
    own: &[(
        "지갑을 비틀어 열려고 했지만 세상에 맙소사. 가진 돈이 없습니다.",
        "You attempt to pry open your wallet but alas.  You are just too miserly.",
    )],
};

/// One row per action of [`TOOL_ACTIONS`], in its order.
const TOOLS: &[Tool] = &[
    Tool {
        action: "CROWBAR",
        job: "pry",
        name: ("상자/창문/문 지레질", "Pry crate, window or door"),
        aim: Aim::Site(PRY),
    },
    Tool {
        action: "HAMMER",
        job: "pull_nails",
        name: ("못 빼내기", "Pull out nails"),
        aim: Aim::Site(Site {
            own: &[(
                "망치로 스스로를 후려칠 뻔합니다. 대상이 손에 닿지 않습니다.",
                "You try to hit yourself with the hammer. But you can't touch this.",
            )],
            ..PRY
        }),
    },
    Tool {
        action: "HACKSAW",
        job: "hacksaw",
        name: ("금속 절단", "Cut metal"),
        aim: Aim::Site(Site {
            own: &[(
                "왜 그런 짓을 하는 거죠? 보일러에 사슬로 묶인 것도 아닌데.",
                "Why would you do that? You're not even chained to a boiler.",
            )],
            ..CUT
        }),
    },
    Tool {
        action: "BOLTCUTTERS",
        job: "bolt_cutters",
        name: ("볼트/철사 절단", "Cut bolts or wires"),
        aim: Aim::Site(Site {
            own: &[(
                "전신의 동맥과 정맥을 깔끔하게 절단해냅니다. 오 잠깐, 아무것도 아니에요.",
                "You neatly sever all of the veins and arteries in your body.  Oh wait, Never mind.",
            )],
            ..CUT
        }),
    },
    Tool {
        action: "OXYTORCH",
        job: "cutting_torch",
        name: ("금속 절단", "Cut up metal"),
        aim: Aim::Site(Site {
            own: &[(
                "우웩. 아세틸렌 기체의 냄새가 독합니다.",
                "Yuck.  Acetylene gas smells weird.",
            )],
            ..CUT
        }),
    },
    Tool {
        action: "PICKAXE",
        job: "pickaxe",
        name: ("돌 파내기", "Dig through rock"),
        aim: Aim::Site(Site {
            question: ("어디를 파낼까요?", "Mine where?"),
            none: None,
            wrong: ("해당 지점을 파낼 수 없습니다.", "You can't mine there."),
            own: &[],
        }),
    },
    Tool {
        action: "JACKHAMMER",
        job: "jackhammer",
        name: ("구멍 뚫기", "Drill"),
        aim: Aim::Site(Site {
            question: ("어디를 뚫을까요?", "Drill where?"),
            none: None,
            wrong: ("해당 지점을 뚫을 수 없습니다.", "You can't drill there."),
            own: &[],
        }),
    },
    Tool {
        action: "DIG",
        job: "dig_pit",
        name: ("여기를 파기", "Dig pit here"),
        aim: Aim::Dig {
            refused: (
                "이곳에 구덩이를 팔 수 없습니다. 물건이나 장애물이 남아있지 않은지, 팔 수 있는 지형인지 확인하세요.",
                "You can't dig a pit in this location.  Ensure it is clear diggable ground with no items or obstacles.",
            ),
        },
    },
    Tool {
        action: "DIG_CHANNEL",
        job: "dig_channel",
        name: ("물길내기", "Dig water channel here"),
        aim: Aim::Dig {
            refused: (
                "이곳에 물길을 낼 수 없습니다. 물건이나 장애물이 남아있지 않은지, 팔 수 있는 지형인지, 흐르는 물에 인접한게 맞는지 확인하세요.",
                "You can't dig a channel in this location.  Ensure it is clear diggable ground with no items or obstacles, adjacent to flowing water.",
            ),
        },
    },
    Tool {
        action: "FILL_PIT",
        job: "fill_pit",
        name: ("구덩이 채우기 / 땅 다지기", "Fill pit / tamp ground"),
        aim: Aim::Site(Site {
            question: ("어느 것을 메웁니까?", "Fill which pit or mound?"),
            none: Some((
                "주변에 메울만한 구덩이나 흙더미가 없습니다.",
                "There is no pit or mound to fill nearby.",
            )),
            wrong: ("채울 것이 없습니다.", "There is nothing to fill."),
            own: &[(
                "스스로가 이렇게나 빨리 죽어서 땅에 묻혀야 한다고는 생각하지 않습니다.",
                "You decide not to bury yourself that early.",
            )],
        }),
    },
    Tool {
        action: "CLEAR_RUBBLE",
        job: "clear_rubble",
        name: ("돌무더기 정리", "Clear rubble"),
        aim: Aim::Site(Site {
            question: ("어느 돌무더기를 치울까요?", "Clear rubble where?"),
            none: Some((
                "근처에 치울만한 돌무더기가 없습니다.",
                "There is no rubble to clear nearby.",
            )),
            wrong: (
                "치울만한 돌무더기가 없습니다.",
                "There's no rubble to clear.",
            ),
            own: &[],
        }),
    },
    Tool {
        action: "MAKEMOUND",
        job: "churn",
        name: ("땅 갈아엎기", "Upturn earth"),
        aim: Aim::Site(Site {
            question: ("어느 곳의 토양을 개간합니까?", "Till soil where?"),
            none: None,
            wrong: (
                "이 땅을 갈아엎을 수 없습니다.",
                "You can't churn up this ground.",
            ),
            own: &[(
                "삽을 타고 펄쩍펄쩍 뛰어다닐까하다가, 이내 생각을 고쳐먹습니다.",
                "You think about jumping on a shovel, but then change up your mind.",
            )],
        }),
    },
    Tool {
        action: "CHOP_TREE",
        job: "chop_tree",
        name: ("벌목", "Chop down a tree"),
        aim: Aim::Site(Site {
            question: ("어느 나무를 벱니까?", "Chop down which tree?"),
            none: Some((
                "근처에 벨 수 있는 나무가 없습니다.",
                "There is no tree to chop down nearby.",
            )),
            wrong: ("그건 베어낼 수 없습니다.", "You can't chop down that."),
            own: &[(
                "이걸로 면도할 정도로 당신이 미친건 아닙니다.",
                "You're not stern enough to shave yourself with THIS.",
            )],
        }),
    },
    Tool {
        action: "CHOP_LOGS",
        job: "chop_logs",
        name: ("나무 줄기를 통나무로 가공", "Chop a Tree Trunk into logs"),
        aim: Aim::Site(Site {
            question: ("어느 나무 줄기를 자릅니까?", "Chop which tree trunk?"),
            none: Some((
                "베어낼 나무 줄기가 없습니다.",
                "There is no tree trunk to chop nearby.",
            )),
            wrong: ("그건 베어낼 수 없습니다.", "You can't chop that."),
            own: &[],
        }),
    },
    Tool {
        action: "LUMBER",
        job: "chop_planks",
        name: ("통나무를 널빤지로 가공", "Cut a log into planks"),
        aim: Aim::Item {
            question: ("무엇을 잘라냅니까?", "Cut up what?"),
            none: (
                "그 물품을 갖고 있지 않습니다!",
                "You do not have that item!",
            ),
        },
    },
    Tool {
        action: "PICK_LOCK",
        job: "pick_lock",
        name: ("자물쇠 따기", "Pick a lock"),
        aim: Aim::Site(Site {
            question: ("어디에 락픽을 사용합니까?", "Use your lockpick where?"),
            none: Some((
                "근처에 딸 수 있는 자물쇠가 없습니다.",
                "There is nothing to lockpick nearby.",
            )),
            wrong: (
                "이건 해정술을 발휘하기에 적합하지 않습니다.",
                "That cannot be picked.",
            ),
            own: &[(
                "콧구멍을 잡아 벌립니다.",
                "You pick your nose and your sinuses swing open.",
            )],
        }),
    },
    Tool {
        action: "FISH_TRAP",
        job: "set_fish_trap",
        name: ("설치하기", "Set"),
        aim: Aim::Site(Site {
            question: ("어디에 통발을 설치합니까?", "Put fish trap where?"),
            none: None,
            wrong: (
                "그곳에서는 물고기를 낚을 수 없다!",
                "You can't fish there!",
            ),
            own: &[],
        }),
    },
    Tool {
        action: "saw_barrel",
        job: "saw_barrel",
        name: ("총열 절단", "Saw down barrel"),
        aim: Aim::Item {
            question: ("총열 자르기", "Saw barrel"),
            none: ("총기가 없습니다.", "You don't have any guns."),
        },
    },
    Tool {
        action: "saw_stock",
        job: "saw_stock",
        name: ("개머리판 절단", "Saw down stock"),
        aim: Aim::Item {
            question: ("개머리판 절단", "Saw stock"),
            none: ("총기가 없습니다.", "You don't have any guns."),
        },
    },
    device("RADIO_OFF", ("켜기", "Turn on")),
    screen("RADIO_ON", ("끄기", "Turn off"), RADIO),
    device("NOISE_EMITTER_OFF", ("켜기", "Turn on")),
    device("NOISE_EMITTER_ON", ("끄기", "Turn off")),
    device("DIRECTIONAL_ANTENNA", ("방향 찾기", "Find direction")),
    device("TELEPORT", ("공간이동", "Teleport yourself")),
    device("PORTAL", ("설치하기", "Place")),
    device("VORTEX", ("사용", "Use")),
    device("CALL_OF_TINDALOS", ("불기", "Blow")),
    device("CAN_GOO", ("쏟아버리기", "Pour out")),
    Tool {
        action: "HAND_CRANK",
        job: "hand_crank",
        name: ("배터리 재충전", "Recharge a battery"),
        aim: Aim::Crank,
    },
    screen("ROBOTCONTROL", ("로봇 해킹", "Hack a robot"), robots::SCREEN),
    screen(
        "VOLTMETER",
        ("전력망 측정", "Measure grid power"),
        grids::VOLTMETER,
    ),
    device(
        "REPORT_FLUID_GRID_CONNECTIONS",
        ("수도망 연결 확인", "Check fluid grid connections"),
    ),
    screen(
        "MODIFY_FLUID_GRID_CONNECTIONS",
        ("수도망 연결 변경", "Modify fluid grid connections"),
        grids::PLUMBING,
    ),
    device("UNFOLD_GENERIC", ("펼쳐놓기", "Unfold")),
    screen("AUTOCLAVE", ("멸균 처리", "Sterilize"), autoclave::SCREEN),
    screen("GUN_CLEAN", ("총기 손질/수리", "Clean/mend a gun"), guns::CLEAN),
    screen("GUN_REPAIR", ("총기 수리", "Repair a gun"), guns::REPAIR),
    screen("WATER_PURIFIER", ("정수", "Purify some water"), purifier::SCREEN),
    screen("REMOTEVEH", ("차량 조종", "Control a vehicle"), remote::SCREEN),
    screen("multicooker", ("제작", "CRAFT"), cooker::SCREEN),
];

const fn device(action: &'static str, name: Text) -> Tool {
    Tool {
        action,
        job: "",
        name,
        aim: Aim::Device,
    }
}

const fn screen(action: &'static str, name: Text, screen: Screen) -> Tool {
    Tool {
        action,
        job: "",
        name,
        aim: Aim::Screen(screen),
    }
}

/// The answer no of every question of a tool.
const NO: u64 = PAGE_LIMIT - 1;

/// BN asks what to do with a radio that is on.
const RADIO: Screen = Screen {
    refused: |world, item| {
        let denial = world.device_denial(item, "RADIO_ON")?;
        Some(devices::refused(world, item, denial))
    },
    page: |page| {
        page.title("라디오:", "Radio:");
        page.row(1, "스캔", "Scan");
        page.row(2, "끄기", "Turn off");
        Some(())
    },
    choose: |game, pick| {
        ensure!(matches!(pick.target, 1 | 2), "no such row");
        use_device(game, pick.item, pick.action, pick.target == 1)
    },
};

/// The places around the survivor clockwise from north, then the own one, as
/// the jobs count them from 1.
const WAYS: [Direction; 8] = [
    Direction::North,
    Direction::NorthEast,
    Direction::East,
    Direction::SouthEast,
    Direction::South,
    Direction::SouthWest,
    Direction::West,
    Direction::NorthWest,
];
const SPOIL: Text = (
    "파낸 물품들을 어디에 놓습니까?",
    "Deposit excavated materials where?",
);
const NO_SPOIL: Text = (
    "파낸 것들을 놓을만한 곳이 없습니다.",
    "There is nowhere to deposit the excavated materials.",
);
const FALL: Text = (
    "나무를 넘어뜨릴 방향을 선택하세요.",
    "Select a direction for the tree to fall in.",
);

fn said(text: Text) -> anyhow::Error {
    Said(Message::new(Tone::Plain, text.0, text.1)).into()
}

fn action_index(action: &str) -> Option<u64> {
    let place = TOOL_ACTIONS.iter().position(|&known| known == action)?;
    u64::try_from(place).ok().filter(|&i| i < ACTION_LIMIT)
}

/// The row of a tool in the use menu.
pub(crate) fn row_for(item: u64, action: &str) -> Option<u64> {
    let action = action_index(action)?;
    (item < TOOL_LIMIT).then_some(TAG | action << ACTION_SHIFT | item << TOOL_SHIFT)
}

fn action_at(index: u64) -> Option<&'static str> {
    TOOL_ACTIONS.get(usize::try_from(index).ok()?).copied()
}

/// The tool and the action of a row of the menu.
pub(crate) fn read(row: u64) -> Option<(u64, &'static str)> {
    if !(TAG..TAG << 1).contains(&row) || row % (1 << TOOL_SHIFT) != 0 {
        return None;
    }
    let rest = row & !TAG;
    Some((
        rest >> TOOL_SHIFT & (TOOL_LIMIT - 1),
        action_at(rest >> ACTION_SHIFT)?,
    ))
}

/// A row of the page of a tool, or the page itself with the item 0.
fn page_row(item: u64, action: &str, target: u64) -> Option<u64> {
    let action = action_index(action).filter(|&action| action < 1 << 8)?;
    let tool = item.checked_shl(PAGE_TOOL_SHIFT as u32)?;
    (item < 1 << (PAGE_ACTION_SHIFT - PAGE_TOOL_SHIFT) && target < PAGE_LIMIT)
        .then_some(ITEM_PAGE | action << PAGE_ACTION_SHIFT | tool | target)
}

fn read_page(row: u64) -> Option<(u64, &'static str, u64)> {
    if row >> 60 != ITEM_PAGE >> 60 {
        return None;
    }
    let tool = row >> PAGE_TOOL_SHIFT & ((1 << (PAGE_ACTION_SHIFT - PAGE_TOOL_SHIFT)) - 1);
    let action = action_at(row >> PAGE_ACTION_SHIFT & 0xff)?;
    Some((tool, action, row & (PAGE_LIMIT - 1)))
}

pub(crate) fn is_page(row: u64) -> bool {
    read_page(row).is_some()
}

pub(crate) fn owns(row: u64) -> bool {
    read(row).is_some() || is_page(row)
}

fn tool(action: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.action == action)
}

fn beside(world: &World) -> impl Iterator<Item = Point> {
    let here = world.player();
    WAYS.into_iter().filter_map(move |way| here.neighbor(way))
}

/// The line of the work menu for this job here. The engine offers one tool of
/// each type, so the order gets the chosen one afterwards.
fn offer(world: &World, job: &str, target: &Target) -> Option<Offer> {
    let offers = world.work_offers(Worker::Survivor, target);
    let mut own = offers.into_iter().filter(|offer| offer.job.id == job);
    let first = own.next()?;
    if first.plan.is_ok() {
        return Some(first);
    }
    Some(own.find(|offer| offer.plan.is_ok()).unwrap_or(first))
}

/// The tree that is cut through and waits for the direction of its fall.
fn falling(world: &World) -> Option<Target> {
    let work = world.current_work()?;
    let waits = work.job == "chop_tree"
        && work.zone == world.active_zone()
        && work.remaining() == 0
        && work.order.answer == Answer::None;
    waits.then(|| work.order.target.clone())
}

fn way_to(world: &World, at: Point, own: Option<u64>) -> Option<u64> {
    let here = world.player();
    if at == here {
        return own;
    }
    let way = WAYS
        .iter()
        .position(|&way| here.neighbor(way) == Some(at))?;
    u64::try_from(way).ok().map(|way| way + 1)
}

/// Whether the job names its tool in the save.
fn works_with_tool(tool: &Tool) -> bool {
    crt_core::work::Job::named(tool.job).is_some_and(|job| !job.tools.is_empty())
}

fn begin(
    game: &mut Session,
    tool: &Tool,
    item: u64,
    target: Target,
    answer: Answer,
) -> Result<Step> {
    let order = Order {
        worker: Worker::Survivor,
        target,
        pick: String::new(),
        tool: works_with_tool(tool).then_some(item),
        answer,
    };
    let from = game.mission.world.player();
    homestead::work::begin(game, tool.job, order, u32::MAX).map_err(|error| {
        match error.downcast::<Words>() {
            Ok(words) => Said(Message::new(Tone::Plain, &words.ko, &words.en)).into(),
            Err(error) => error,
        }
    })?;
    // BN asks for the fall when the tree is cut through, not before.
    if tool.job == "chop_tree" && falling(&game.mission.world).is_some() {
        game.tell(Message::new(Tone::Plain, FALL.0, FALL.1));
        return Ok(Step::ChangedSquare { from });
    }
    Ok(Step::Then(After::Map))
}

/// Start the job on a square that the player chose or that is the only one.
fn work_at(game: &mut Session, tool: &Tool, item: u64, site: &Site, at: Point) -> Result<Step> {
    let world = &game.mission.world;
    let here = world.player();
    ensure!(
        at == here || beside(world).any(|p| p == at),
        "choose an adjacent square"
    );
    let target = Target::Square(at);
    let Some(offer) = offer(world, tool.job, &target) else {
        let answer = site.own.first().filter(|_| at == here);
        return Err(said(*answer.unwrap_or(&site.wrong)));
    };
    let answer = match offer.ask {
        // A trap takes the bait that it holds, else all that fits.
        Ask::Amount { most } => {
            let loaded = world.tool_charges(item).unwrap_or(0).into();
            Answer::Amount(if loaded == 0 { most } else { loaded })
        }
        _ => Answer::None,
    };
    begin(game, tool, item, target, answer)
}

fn choose_site(
    game: &mut Session,
    tool: &Tool,
    item: u64,
    site: &Site,
    deed: &Deed,
) -> Result<Step> {
    let world = &game.mission.world;
    let from = world.player();
    if tool.job == "chop_tree" {
        if let Some(target) = falling(world) {
            let Deed::Square(at) = *deed else {
                return Ok(Step::Square { from });
            };
            let way = way_to(world, at, Some(9)).ok_or_else(|| said(FALL))?;
            return begin(game, tool, item, target, Answer::Amount(way));
        }
    }
    if let Deed::Square(at) = *deed {
        return work_at(game, tool, item, site, at);
    }
    let Some(none) = site.none else {
        return Ok(Step::Square { from });
    };
    let fits = |&p: &Point| offer(world, tool.job, &Target::Square(p)).is_some();
    let mut found = beside(world).chain([from]).filter(fits);
    match (found.next(), found.next()) {
        (None, _) => Err(said(none)),
        (Some(at), None) => work_at(game, tool, item, site, at),
        _ => Ok(Step::Square { from }),
    }
}

fn choose_dig(
    game: &mut Session,
    tool: &Tool,
    item: u64,
    refused: Text,
    deed: &Deed,
) -> Result<Step> {
    let world = &game.mission.world;
    let from = world.player();
    let target = Target::Square(from);
    let order = Order {
        worker: Worker::Survivor,
        target: target.clone(),
        pick: String::new(),
        tool: Some(item),
        answer: Answer::None,
    };
    // A pit that is already begun keeps its place for the spoil.
    let paused = world.current_work().filter(|work| {
        work.zone == world.active_zone()
            && work.continues(tool.job, &order)
            && work.order.answer != Answer::None
    });
    if paused.is_some() {
        return begin(game, tool, item, target, Answer::None);
    }
    if !offer(world, tool.job, &target).is_some_and(|offer| offer.plan.is_ok()) {
        return Err(said(refused));
    }
    let passable = |p: Point| world.map().at(p).is_some_and(|c| c.move_cost().is_some());
    let mut spots = beside(world).chain([from]).filter(|&p| passable(p));
    let at = match (deed_square(deed)?, spots.next(), spots.next()) {
        (Some(at), ..) => at,
        (None, None, _) => return Err(said(NO_SPOIL)),
        (None, Some(at), None) => at,
        _ => return Ok(Step::Square { from }),
    };
    let way = way_to(world, at, Some(9)).ok_or_else(|| said(NO_SPOIL))?;
    begin(game, tool, item, target, Answer::Amount(way))
}

fn deed_square(deed: &Deed) -> Result<Option<Point>> {
    match *deed {
        Deed::Act('.') => Ok(None),
        Deed::Square(at) => Ok(Some(at)),
        _ => bail!("no such action"),
    }
}

/// The items that the job of a tool can take, with the reason when one cannot
/// be cut now.
fn targets(world: &World, tool: &Tool) -> Vec<(u64, Option<Words>)> {
    let mut found: Vec<_> = world
        .instances()
        .filter_map(|it| {
            let offer = offer(world, tool.job, &Target::Item(it.id))?;
            Some((it.id, offer.plan.err()))
        })
        .collect();
    found.sort_by_key(|&(id, _)| id);
    found
}

/// The charger has nothing to do for a full cell.
fn charged(world: &World, charger: Item, cell: Item) -> anyhow::Error {
    let name = |language, kind| crate::view::names::said_name(language, world, kind);
    let ko = (name(Language::Ko, charger), name(Language::Ko, cell));
    let en = (name(Language::En, charger), name(Language::En, cell));
    let message = Message::new(
        Tone::Plain,
        &format!("{}: {}은(는) 이미 충전되어 있습니다.", ko.0, ko.1),
        &format!(
            "You could use the {} to charge its {}, but it's already charged.",
            en.0, en.1
        ),
    );
    Said(message).into()
}

/// Use a device and tell what came of it.
fn use_device(game: &mut Session, item: u64, action: &str, scan: bool) -> Result<Step> {
    let world = &mut game.mission.world;
    let lines = world.use_device(item, action, scan)?.map_err(|denial| {
        let (ko, en) = devices::refused(world, item, denial);
        Said(Message::new(Tone::Plain, &ko, &en))
    })?;
    if let Some(message) = devices::acted(world, &lines) {
        game.tell(message);
    }
    Ok(Step::Then(After::Map))
}

fn allowed(world: &World, screen: &Screen, item: u64) -> Result<()> {
    match (screen.refused)(world, item) {
        Some((ko, en)) => Err(Said(Message::new(Tone::Plain, &ko, &en)).into()),
        None => Ok(()),
    }
}

/// Do what a row of this file says.
pub(crate) fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    if let Some((item, action, target)) = read_page(row) {
        let tool = tool(action).context("no such tool")?;
        let known = game.mission.world.tool_use(item, action).is_some();
        ensure!(known, "no such tool");
        ensure!(matches!(deed, Deed::Act('.')), "no such action");
        if let Aim::Screen(screen) = &tool.aim {
            if target == NO {
                return Ok(Step::Then(After::Map));
            }
            allowed(&game.mission.world, screen, item)?;
            let pick = Pick {
                item,
                action,
                target,
            };
            return (screen.choose)(game, &pick);
        }
        return begin(game, tool, item, Target::Item(target), Answer::None);
    }
    let (item, action) = read(row).context("no such row")?;
    let world = &game.mission.world;
    ensure!(world.tool_use(item, action).is_some(), "no such tool");
    ensure!(
        matches!(deed, Deed::Act('.') | Deed::Square(_)),
        "no such action"
    );
    let tool = tool(action).context("no such tool")?;
    if let Aim::Screen(screen) = &tool.aim {
        ensure!(matches!(deed, Deed::Act('.')), "no such action");
        allowed(world, screen, item)?;
        let page = page_row(item, action, 0).context("item out of range")?;
        if action == "multicooker" && world.sees_cooker_visions(item) {
            return cooker::look_at_screen(game, item, page);
        }
        return Ok(Step::Page(page));
    }
    if matches!(tool.aim, Aim::Device) {
        ensure!(matches!(deed, Deed::Act('.')), "no such action");
        if action == "REPORT_FLUID_GRID_CONNECTIONS" {
            allowed(world, &grids::PLUMBING, item)?;
            return Ok(grids::report(game));
        }
        return use_device(game, item, action, false);
    }
    if world.is_riding() {
        return Err(said((
            "탑승 중에는 할 수 없습니다.",
            "You cannot do that while mounted.",
        )));
    }
    match &tool.aim {
        Aim::Device | Aim::Screen(_) => bail!("no job"),
        Aim::Site(site) => choose_site(game, tool, item, site, deed),
        &Aim::Dig { refused } => choose_dig(game, tool, item, refused, deed),
        Aim::Crank => {
            if let Some((cell, true)) = world.crank_cell(item) {
                let known = world.instance(item).context("no such tool")?;
                return Err(charged(world, known.kind, cell));
            }
            begin(game, tool, item, Target::Item(item), Answer::None)
        }
        Aim::Item { none, .. } => {
            let found = targets(world, tool);
            // BN takes a log on the own square without a question.
            let here = world.player();
            let underfoot = found.iter().find(|&&(id, _)| {
                action == "LUMBER"
                    && world
                        .instance(id)
                        .is_some_and(|it| it.position == Some(here))
            });
            if let Some(&(id, _)) = underfoot {
                return begin(game, tool, item, Target::Item(id), Answer::None);
            }
            if found.is_empty() {
                return Err(said(*none));
            }
            Ok(Step::Page(
                page_row(item, action, 0).context("item out of range")?,
            ))
        }
    }
}

fn label(tool: &Tool, language: Language) -> String {
    let (ko, en) = tool.name;
    language
        .lookup_inline(en, None, None)
        .unwrap_or(language.text(ko, en))
        .to_owned()
}

/// The question of the open cursor, as BN's popup shows it.
fn question(world: &World, action: &str) -> Option<Text> {
    if action == "CHOP_TREE" && falling(world).is_some() {
        return Some(FALL);
    }
    Some(match &tool(action)?.aim {
        Aim::Site(site) => site.question,
        Aim::Dig { .. } => SPOIL,
        Aim::Item { question, .. } => *question,
        Aim::Crank | Aim::Device | Aim::Screen(_) => return None,
    })
}

fn shown_row(world: &World, it: &ToolUse, language: Language) -> Option<PanelRow> {
    let tool = tool(it.action)?;
    let state = if it.equipped {
        language.text("장비 중", "In use").to_owned()
    } else {
        format!("×{}", it.count)
    };
    let action = label(tool, language);
    let name = language.item_name_of(world, it.kind).to_owned();
    let mut row = PanelRow::new(row_for(it.item, it.action)?, [name, action.clone(), state]);
    let asked = question(world, it.action).map(|(ko, en)| language.text(ko, en));
    row.detail = match asked {
        Some(asked) => format!("{action}: {asked}"),
        None => action,
    };
    let refused = match &tool.aim {
        Aim::Device => world
            .device_denial(it.item, it.action)
            .map(|denial| devices::refused(world, it.item, denial)),
        Aim::Screen(screen) => (screen.refused)(world, it.item),
        _ => None,
    };
    if let Some((ko, en)) = refused {
        row.enabled = false;
        row.detail = language.text(&ko, &en).to_owned();
    }
    Some(row)
}

/// The item of a row of this file.
pub(crate) fn row_item(row: u64) -> Option<u64> {
    read(row).map(|(item, _)| item)
}

/// BN draws a tool gray only for its charges (`has_enough_charges`). The other
/// refusals come from the use itself, which closes the window.
pub(crate) fn listed_gray(world: &World, row: u64, language: Language) -> Option<String> {
    let (item, action) = read(row)?;
    let denial = world
        .device_denial(item, action)
        .filter(|denial| matches!(denial, crt_core::DeviceDenial::NeedsCharges(_)))?;
    let (ko, en) = devices::refused(world, item, denial);
    Some(language.text(&ko, &en).to_owned())
}

/// The rows of this file in the use menu.
pub(crate) fn rows(world: &World, language: Language) -> Vec<PanelRow> {
    world
        .tool_uses()
        .iter()
        .filter_map(|it| shown_row(world, it, language))
        .collect()
}

/// The question over the map while the player chooses a square for a tool.
pub(crate) fn title(world: &World, menu: &PanelMenu, language: Language) -> Option<String> {
    menu.cursor?;
    let (_, action) = read(menu.row?)?;
    let (ko, en) = question(world, action)?;
    Some(language.text(ko, en).to_owned())
}

/// The squares that fit the open question, which BN highlights.
pub(crate) fn squares(world: &World, menu: &PanelMenu) -> Vec<Point> {
    let known = menu.row.and_then(read).and_then(|(_, action)| tool(action));
    let Some(tool) = known else {
        return Vec::new();
    };
    let around = beside(world).chain([world.player()]);
    match &tool.aim {
        Aim::Site(_) if tool.job == "chop_tree" && falling(world).is_some() => Vec::new(),
        Aim::Site(site) if site.none.is_some() => around
            .filter(|&p| offer(world, tool.job, &Target::Square(p)).is_some())
            .collect(),
        Aim::Dig { .. } => around
            .filter(|&p| world.map().at(p).is_some_and(|c| c.move_cost().is_some()))
            .collect(),
        _ => Vec::new(),
    }
}

/// The list of the items that a tool can be used on.
pub(crate) fn page(game: &Session, menu: &PanelMenu, language: Language) -> Option<ListPanel> {
    let (item, action, target) = read_page(menu.pages.last()?.key)?;
    let world = &game.mission.world;
    let tool = tool(action)?;
    if let Aim::Screen(screen) = &tool.aim {
        let pick = Pick {
            item,
            action,
            target,
        };
        let mut page = Page::new(world, language, &pick);
        (screen.page)(&mut page)?;
        return Some(page.list);
    }
    let (ko, en) = question(world, action)?;
    let mut list = ListPanel::new(PANEL.id, language.text(ko, en));
    list.rows = targets(world, tool)
        .into_iter()
        .filter_map(|(id, refused)| {
            let it = world.instance(id)?;
            let place = if it.position.is_some() {
                language.text("바닥", "On the ground")
            } else {
                language.text("소지", "Carried")
            };
            let name = language.item_name_of(world, it.kind);
            let mut row = PanelRow::new(page_row(item, action, id)?, [name, place]);
            row.enabled = refused.is_none();
            row.detail = refused.map_or_else(
                || label(tool, language),
                |words| language.text(&words.ko, &words.en).to_owned(),
            );
            Some(row)
        })
        .collect();
    list.action('.', language.text("결정", "Choose"));
    Some(list)
}

#[cfg(test)]
mod tests;
