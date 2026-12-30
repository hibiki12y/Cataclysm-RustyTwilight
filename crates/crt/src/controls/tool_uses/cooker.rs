//! BN `multicooker_iuse`: the menus of a portable multi cooker.

use anyhow::{bail, Context, Result};
use crt_core::{CookerNote, CookerState};

use super::screens::{Page, Pick, Screen};
use crate::{
    controls::{
        panels::{After, Step},
        Session,
    },
    messages::Message,
    view::{marks::Tone, Language},
};

pub(super) const SCREEN: Screen = Screen {
    refused: |world, item| {
        if world.oxygen().is_some() {
            return Some((
                "수중에서는 할 수 없습니다.".to_owned(),
                "You can't do that while underwater.".to_owned(),
            ));
        }
        let low = world.cooker_state(item)? == CookerState::Idle { ready: false };
        low.then(|| {
            (
                "배터리가 부족합니다.".to_owned(),
                "Batteries are low.".to_owned(),
            )
        })
    },
    page,
    choose,
};

const START: u64 = 1;
const STOP: u64 = 2;
const TAKE: u64 = 3;
const SURE: u64 = 4;
/// The dishes by their place in the list.
const DISHES: u64 = 1 << 8;
/// A dish and the number of batches in the last 6 bits.
const BATCHES: u64 = 1 << 20;

fn page(page: &mut Page) -> Option<()> {
    let (world, language, item) = (page.world, page.language, page.item);
    match page.target {
        0 => {
            page.title("옵션 선택:", "Choose option:");
            match world.cooker_state(item)? {
                CookerState::Idle { .. } => page.row(START, "제작 시작", "Start crafting"),
                CookerState::Cooking { result, seconds } => {
                    let name = language.item_name_of(world, result);
                    let minutes = seconds.div_ceil(60);
                    let left = language.text("분 남음", " min left");
                    page.text(vec![format!("{name}: {minutes}{left}")]);
                    page.row(STOP, "제작 중단", "Stop crafting");
                }
                CookerState::Done { .. } => page.row(TAKE, "물품 제거", "Remove Product"),
            }
        }
        START => {
            page.title("원하는 제작법 선택:", "Choose desired recipe:");
            for (row, dish) in (DISHES..).zip(world.cooker_dishes(item).ok()?) {
                let name = language.item_name_of(world, dish.result);
                let charges = dish.charges;
                let ko = format!("{name} ({charges} 충전량)");
                let en = format!("{name} ({charges} charges)");
                page.row(row, &ko, &en);
                page.enable(dish.possible);
            }
        }
        STOP => {
            page.title("정말로 중단합니까?", "Really stop?");
            page.query_yn(SURE);
        }
        dish if (DISHES..BATCHES).contains(&dish) => {
            page.title("일괄 수량 선택:", "Choose batch count:");
            let dishes = world.cooker_dishes(item).ok()?;
            let recipe = &dishes.get((dish - DISHES) as usize)?.recipe;
            for (n, batch) in (1..).zip(world.cooker_batches(item, recipe).ok()?) {
                let charges = batch.charges;
                let ko = format!("{n} 묶음 ({charges} 충전량)");
                let en = format!("{n} batches ({charges} charges)");
                page.row(BATCHES + (dish - DISHES) * 64 + n, &ko, &en);
                page.enable(batch.possible);
            }
        }
        _ => return None,
    }
    Some(())
}

fn choose(game: &mut Session, pick: &Pick) -> Result<Step> {
    let &Pick { item, target, .. } = pick;
    let world = &mut game.mission.world;
    let note = match target {
        START if world.cooker_dishes(item)?.is_empty() => {
            game.tell(Message::new(
                Tone::Warn,
                "이것으로 뭘 만들 수 있을지 아직 잘 모르겠습니다.",
                "You don't know of anything you could craft with this.",
            ));
            return Ok(Step::Then(After::Map));
        }
        START | STOP => return pick.open(target),
        SURE => world.stop_cooker(item)?,
        TAKE => world.take_from_cooker(item)?,
        BATCHES.. => {
            let (dish, batch) = ((target - BATCHES) / 64, (target - BATCHES) % 64);
            let dishes = world.cooker_dishes(item)?;
            let dish = dishes.get(dish as usize).context("no such dish")?;
            world.start_cooker(item, &dish.recipe, batch as u16)?
        }
        DISHES.. => return pick.open(target),
        _ => bail!("no such row"),
    };
    let world = &game.mission.world;
    let kind = world.instance(item).context("no such cooker")?.kind;
    let name = |language, kind| crate::view::names::said_name(language, world, kind).to_owned();
    let (ko, en) = (name(Language::Ko, kind), name(Language::En, kind));
    let dish = |kind| (name(Language::Ko, kind), name(Language::En, kind));
    let (tone, ko, en) = match note {
        CookerNote::Hums => (
            Tone::Good,
            format!("{ko}이(가) 웅웅거리기 시작합니다."),
            format!("The {en} begins to hum."),
        ),
        CookerNote::NeedsCharges(charges) => (
            Tone::Warn,
            format!("이 물품을 제작하려면 {ko}에 충전량이 {charges}만큼 필요합니다."),
            format!("The {en} needs {charges} charges to create this."),
        ),
        CookerNote::Stopped => (
            Tone::Plain,
            "제작을 멈췄습니다.".to_owned(),
            "You stop crafting.".to_owned(),
        ),
        CookerNote::RanOut => (
            Tone::Warn,
            "배터리가 부족합니다.".to_owned(),
            "Batteries are low.".to_owned(),
        ),
        CookerNote::Took(kind) => {
            let (dish_ko, dish_en) = dish(kind);
            (
                Tone::Good,
                format!("{dish_ko}을(를) {ko}에서 끄집어냅니다."),
                format!("You got the {dish_en} from the {en}."),
            )
        }
        CookerNote::NoVessel(kind) => {
            let (dish_ko, dish_en) = dish(kind);
            (
                Tone::Plain,
                format!("{dish_ko}을(를) 담을 적절한 용기가 없습니다."),
                format!("You don't have a suitable container to store your {dish_en}."),
            )
        }
    };
    game.tell(Message::new(tone, &ko, &en));
    Ok(Step::Then(After::Map))
}
