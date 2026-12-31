//! BN `iexamine` asks one yes/no question about an object with a single use,
//! and says why when the survivor cannot use it. An object with several uses
//! keeps its list.
use anyhow::{ensure, Result};
use crt_core::{
    work::{Offer, Words},
    Definition, Point, World,
};

use super::{
    examine::{self, option, AGAIN, GATE, HARVEST, LEAVE, NO_SWIPE},
    Key, Language, ListPanel, Page, PanelMenu, Session, EXAMINE,
};
use crate::view::names::said_name;

/// One use of the object and the words that ask for it.
pub(super) struct Question {
    pub row: u64,
    title: String,
}

fn name(language: Language, def: &Definition) -> &str {
    match language {
        Language::Ko => Language::scenario_korean_tile_name(def),
        _ => language.terrain_or_furniture_name(def),
    }
}

fn cards(world: &World, at: Point) -> bool {
    matches!(
        world.examine_action(at),
        Some("cardreader" | "cardreader_fp")
    )
}

/// What the reader accepts from the survivor right now.
fn swipe(jobs: &[Offer]) -> Option<&Offer> {
    jobs.iter().find(|o| {
        o.plan.is_ok() && matches!(o.job.id, "swipe_id" | "press_mask" | "lock_reader_doors")
    })
}

/// The hacking question comes after the card was refused, as in BN. A mask
/// that opens the doors leaves nothing to hack.
pub(super) fn valid_no_swipe(game: &Session, menu: &PanelMenu, at: Point) -> bool {
    let world = &game.mission.world;
    let past = |page: &Page| page.key == NO_SWIPE && page.row == NO_SWIPE;
    let jobs = examine::offers(game, at);
    let hacks = jobs.iter().filter(|o| o.job.id == "hack_lock");
    cards(world, at)
        && examine::lock_only(world, at)
        && swipe(&jobs).is_some()
        && match menu.pages.as_slice() {
            [_, page] => past(page) && hacks.count() > 0,
            [_, page, tools] => {
                past(page)
                    && examine::choosing_tool(tools)
                    && hacks.filter(|o| o.plan.is_ok()).count() == 2
            }
            _ => false,
        }
}

/// The card is asked for until the survivor has refused to give it.
pub(super) fn swiping(game: &Session, at: Point, jobs: &[Offer]) -> bool {
    cards(&game.mission.world, at)
        && swipe(jobs).is_some()
        && !game.panel.pages.iter().any(|p| p.key == NO_SWIPE)
}

pub(super) fn asks_hack_next(game: &Session, at: Point, jobs: &[Offer]) -> bool {
    swiping(game, at, jobs) && jobs.iter().any(|o| o.job.id == "hack_lock")
}

/// The job that BN asks for right after `job`: the next game, or the lid of
/// the vat that has just been filled.
fn next(job: &str) -> Option<&'static str> {
    match job {
        "slot_machine" => Some("slot_machine"),
        "vat_pour" => Some("vat_ferment"),
        _ => None,
    }
}

fn asking_again(game: &Session) -> bool {
    matches!(game.panel.pages.as_slice(), [_, page] if page.key == AGAIN && page.row == AGAIN)
}

/// The offer of the second question on this square.
fn again(jobs: &[Offer]) -> Option<&Offer> {
    jobs.iter()
        .find(|o| o.plan.is_ok() && matches!(o.job.id, "slot_machine" | "vat_ferment"))
}

pub(super) fn valid_again(game: &Session, menu: &PanelMenu, at: Point) -> bool {
    matches!(menu.pages.as_slice(), [_, page] if page.key == AGAIN && page.row == AGAIN)
        && again(&examine::offers(game, at)).is_some()
}

/// The question for the only use of the square. A known trap and a building
/// site have rows of their own, so they keep the list.
pub(super) fn of(
    game: &Session,
    at: Point,
    jobs: &[Offer],
    language: Language,
) -> Option<Question> {
    let world = &game.mission.world;
    if !examine::lock_only(world, at) {
        return None;
    }
    let cell = world.map().at(at)?;
    let def = cell.furniture.unwrap_or(cell.terrain);
    let name = name(language, def);
    let action = world.examine_action(at)?;
    let near = at != world.player() && examine::ready_for_site(game);
    let ask = |row, ko: String, en: String| {
        Some(Question {
            row,
            title: language.text(&ko, &en).to_owned(),
        })
    };
    if action == "controls_gate" && near && jobs.is_empty() {
        return ask(
            GATE,
            format!("{name}을(를) 사용합니까?"),
            format!("Use the {name}?"),
        );
    }
    if action == "aggie_plant" && near && examine::flag(cell, "GROWTH_HARVEST") {
        return ask(
            HARVEST,
            format!("{name}을(를) 수확합니까?"),
            format!("Harvest the {name}?"),
        );
    }
    let offer = if cards(world, at) {
        swipe(jobs).filter(|_| swiping(game, at, jobs))?
    } else if asking_again(game) {
        again(jobs)?
    } else {
        let [offer] = jobs else {
            return None;
        };
        offer
    };
    if offer.plan.is_err() {
        return None;
    }
    let (ko, en) = match offer.job.id {
        "clear_rubble" => (
            format!("{name}을(를) 치웁니까?"),
            format!("Clear up that {name}?"),
        ),
        "cover_pit" => (
            "구덩이에 나무판을 올립니까?".into(),
            "Place a plank over the pit?".into(),
        ),
        "uncover_pit" => ("덮개를 제거합니까?".into(), "Remove cover?".into()),
        "forage_poppy" => (format!("{name}에서 채집합니까?"), format!("Pick {name}?")),
        "forage_dahlia" if offer.plan.as_ref().is_ok_and(|p| p.note.is_some()) => (
            format!("뿌리를 파낼 도구가 없습니다. 그래도 {name}을(를) 수확합니까?"),
            format!("You don't have a digging tool to dig up roots.  Pick {name} anyway?"),
        ),
        "forage_dahlia" => (format!("{name}에서 채집합니까?"), format!("Pick {name}?")),
        "forage_hickory_root" => (
            format!("{name}을(를) 파냅니까? 나무를 죽이게 됩니다!"),
            format!("Dig up {name}?  This kills the tree!"),
        ),
        "marloss_harvest" if action == "flower_marloss" => {
            (format!("{name}에서 채집합니까?"), format!("Pick {name}?"))
        }
        "marloss_harvest" | "egg_sack" => (
            format!("{name}을(를) 수확합니까?"),
            format!("Harvest the {name}?"),
        ),
        "crop_fertilize" => (
            format!("{name}에 비료를 줍니까?"),
            format!("Fertilize the {name}?"),
        ),
        "fold_tent" | "fold_furniture" if !matches!(action, "fireplace" | "transform") => (
            format!("{name}을(를) 해체합니까?"),
            format!("Take down the {name}?"),
        ),
        "swipe_id" => (
            "ID 카드를 인식기에 긁습니까?".into(),
            "Swipe your ID card?".into(),
        ),
        "press_mask" => (
            "인식기에 마스크를 가져다댑니까?".into(),
            "Press mask on the reader?".into(),
        ),
        "lock_reader_doors" => ("문을 잠그겠습니까?".into(), "Lock doors?".into()),
        "gas_pump" => (
            format!("{name}을(를) 사용합니까?"),
            format!("Use the {name}?"),
        ),
        "slot_machine" if asking_again(game) => (
            "$10에 다시 시작합니까?".into(),
            "Play again for $10?".into(),
        ),
        "slot_machine" => ("$10를 넣습니까?".into(), "Insert $10?".into()),
        "furnace_light" if action == "arcfurnace_empty" => (
            "용광로를 작동시킬까요?".into(),
            "Turn on the furnace?".into(),
        ),
        "furnace_light" => ("가마에 불을 지핍니까?".into(), "Fire the kiln?".into()),
        "ore_smelter_start" => {
            let (ores, coal) = world.smelter_load(at);
            (
                format!("광석 {ores}개를 제련하려면 목탄 {coal}개가 필요합니다. 계속합니까?"),
                format!("Smelting {ores} ores will require {coal} charcoal.  Continue?"),
            )
        }
        // BN shows the time in a menu of one row before it asks.
        "cloning_vat_cancel" => {
            let left = offer.label.as_ref()?;
            (
                format!(
                    "배양 과정을 취소합니까? 내부 개체가 사망할 것입니다. ({})",
                    left.ko
                ),
                format!(
                    "Cancel incubation process?  This will kill the specimen inside.  ({})",
                    left.en
                ),
            )
        }
        "nanoforge" => (
            "초합금 용광로를 사용할까요? 금속판 1장과 나노제작물질 용기 5개가 필요합니다.".into(),
            "Use the superalloy forge? Requires 1 sheet metal and 5 nanomaterial canisters.".into(),
        ),
        "vat_check" => ("양조를 끝냅니까?".into(), "Finish brewing?".into()),
        "vat_ferment" => (
            "발효를 시작합니까?".into(),
            "Start fermenting cycle?".into(),
        ),
        "vat_pour" if action == "fvat_empty" => {
            let brew = world.map().catalog().item_kind(&offer.order.pick)?;
            let name = |language: Language| said_name(language, world, brew);
            (
                format!("발효통 안에 {}을(를) 넣습니까?", name(Language::Ko)),
                format!("Set {} in the vat?", name(Language::En)),
            )
        }
        "nerve_cluster" => (
            "이건 꽤 중요해보입니다. 신경 다발을 찢어 엽니까?".into(),
            "This looks important.  Tear open nerve cluster?".into(),
        ),
        "slip_bars" => (
            format!("{name}을(를) 빠져나갑니까?"),
            format!("Slip through the {name}?"),
        ),
        "temple_fswitch" => (
            format!("{name}을(를) 누릅니까?"),
            format!("Flip the {name}?"),
        ),
        "temple_pedestal" => (
            "가지고 있는 돌 눈 조각을 받침대 위에 올려두겠습니까?".into(),
            "Place your petrified eye on the pedestal?".into(),
        ),
        "temple_pedestal_wyrm" => (
            "받침대에서 돌 눈 조각을 제거합니까?".into(),
            "Remove the petrified eye from the pedestal?".into(),
        ),
        _ => return None,
    };
    ask(offer.row(), ko, en)
}

impl Question {
    pub(super) fn list(self, language: Language, can_take: bool) -> ListPanel {
        let mut list = ListPanel::new(EXAMINE.id, &self.title);
        examine::query_yn(&mut list, self.row, LEAVE, language);
        if can_take {
            option(
                &mut list,
                examine::TAKE,
                'g',
                language.text("물건 줍기", "Get items"),
            );
        }
        list.action('.', language.text("선택", "Select"));
        list
    }
}

/// BN starts these without a question.
pub(super) fn immediate(world: &World, at: Point, jobs: &[Offer]) -> bool {
    let [offer] = jobs else {
        return false;
    };
    let free = world.vehicle_at(at).is_none()
        && world.npc_at(at).is_none()
        && !world
            .monsters()
            .iter()
            .any(|m| m.hp > 0 && m.position == at);
    offer.plan.is_ok()
        && examine::lock_only(world, at)
        && match offer.job.id {
            "clear_rubble" => free && at != world.player(),
            "maple_tap" | "ore_smelter_check" | "fungal_flower" => true,
            // An eye that lies on the pedestal already is not asked for.
            "temple_pedestal" => world.item_at(at).is_some(),
            _ => false,
        }
}

/// BN says nothing about a missing plank and only names the pit.
pub(super) fn unusable_pit(world: &World, at: Point, jobs: &[Offer]) -> bool {
    world.examine_action(at) == Some("pit")
        && examine::lock_only(world, at)
        && jobs.iter().all(|o| o.plan.is_err())
}

/// The reason that all uses share, when nothing can be done. BN prints it and
/// opens no menu. The goods of a non-empty vending machine stay readable even
/// without money on a cash card (matching BN `src/iexamine.cpp:938-940`).
pub(super) fn refusal(
    game: &Session,
    at: Point,
    menu: &ListPanel,
    jobs: &[Offer],
) -> Option<Words> {
    let world = &game.mission.world;
    let action = world.examine_action(at)?;
    if !examine::lock_only(world, at)
        || menu.rows.iter().any(|r| r.enabled && r.id != examine::TAKE)
        || matches!(action, "fireplace" | "curtains" | "sign" | "multicooker")
        || (action == "vending"
            && jobs
                .iter()
                .any(|o| o.job.id == "vending" && !o.order.pick.is_empty()))
    {
        return None;
    }
    let shown = |o: &&Offer| menu.rows.iter().any(|r| r.id == o.row());
    let mut reasons = jobs.iter().filter(shown).map(|o| o.plan.as_ref().err());
    let first = reasons.next()??;
    reasons
        .all(|r| r.is_some_and(|r| r.en == first.en))
        .then(|| first.clone())
}

/// Why nothing can be sown on this mound, in BN's order.
fn unsown(world: &World, at: Point, seeds: usize) -> Option<(&'static str, &'static str)> {
    if world.weather().is_some_and(|w| w.temperature_c < 10.) {
        Some((
            "너무 추워서 어떤 것도 심을 수 없습니다.",
            "It is too cold to plant anything now.",
        ))
    } else if seeds == 0 {
        Some((
            "심을 수 있는 씨앗이 없습니다.",
            "You have no seeds to plant.",
        ))
    } else if world.item_at(at).is_some() {
        Some(("뭔가 있는 것 같습니다.", "Something's lying there…"))
    } else {
        None
    }
}

impl Session<'_> {
    /// A mound of earth leads straight to the choice of the seed.
    pub(super) fn examine_mound(&mut self, at: Point) -> Result<()> {
        let seeds = self.homestead.seeds(&self.mission).len();
        if let Some((ko, en)) = unsown(&self.mission.world, at, seeds) {
            self.examine_message(ko, en);
            return self.pickup_after_examine(at);
        }
        self.examine_sowing(at)
    }

    /// Go on with the question that follows a finished job.
    pub(super) fn ask_again(&mut self, at: Point, job: &str) -> Result<()> {
        let Some(job) = next(job) else {
            return Ok(());
        };
        let jobs = examine::offers(self, at);
        if !again(&jobs).is_some_and(|o| o.job.id == job) {
            return Ok(());
        }
        self.open_panel(EXAMINE.id)?;
        self.panel.cursor = None;
        self.panel.pages = vec![
            Page {
                key: Key::Square(at).id(),
                row: 0,
            },
            Page {
                key: AGAIN,
                row: AGAIN,
            },
        ];
        self.panel.row = None;
        Ok(())
    }

    /// `n` at the card question: BN goes on to the hacking question.
    pub(super) fn refuse_swipe(&mut self, at: Point) -> Result<()> {
        let row = NO_SWIPE;
        self.panel.pages.push(Page { key: row, row });
        self.panel.read = 0;
        self.panel.filter.clear();
        self.panel.row = None;
        let list = examine::list(self, at, Language::En);
        ensure!(!list.rows.is_empty(), "no hacking question");
        Ok(())
    }
}
