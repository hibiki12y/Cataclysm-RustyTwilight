//! The menus of the big machines: BN `iexamine::autodoc`, `elevator` and
//! `autoclave_empty`. Their work runs through the usual jobs and windows.
use anyhow::{ensure, Context, Result};
use crt_core::{work::Offer, Named, Point, World};

use super::{
    examine, nanofab, Deed, Key, Language, ListPanel, Page, PanelMenu, Session, Step, Target,
    Worker, EXAMINE,
};
use crate::{
    controls::{levels, panels::After, powers::blood, Notice, PowersPage},
    view::panels::PanelRow,
};

const INSTALL: u64 = examine::TAKE + 20;
const UNINSTALL: u64 = examine::TAKE + 21;
/// The liquid in a bathtub, which has the menu of a keg.
const STORED: u64 = examine::TAKE + 22;
/// What can go into a smoking rack or a mill.
const LOADING: u64 = examine::TAKE + 23;
/// The floors follow, from -10 to 10.
const FLOOR: u64 = examine::TAKE + 40;
const LOWEST: i8 = -10;
/// BN MENU_AUTOASSIGN.
pub(super) const LETTERS: &str = "1234567890abcdefghijk";
/// The treatments with the letters of BN.
const TREATMENTS: [(&str, char); 4] = [
    ("autodoc_splint", 's'),
    ("autodoc_wounds", 'w'),
    ("autodoc_radiation", 'r'),
    ("autodoc_blood", 'b'),
];

/// A row with its letter. The letters of BN are not free for a button.
pub(super) fn option(list: &mut ListPanel, row: u64, key: char, label: &str) {
    list.rows.push(PanelRow {
        shortcut: Some(key),
        ..PanelRow::new(row, [label])
    });
}

fn autodoc(world: &World, at: Point, jobs: &[Offer], language: Language) -> Option<ListPanel> {
    let station = world.autodoc(at).filter(|s| s.patient)?;
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(
        EXAMINE.id,
        tr(
            "오토닥 Mk. 11. 현재 상태 : 활성화. 원하는 수술을 선택하십시오",
            "Autodoc Mk. XI.  Status: Online.  Please choose operation",
        ),
    );
    let (arms, legs) = (station.arm_splints, station.leg_splints);
    let warning = tr(
        "경고: 작업자 없음\n  \
         적절한 조작자 없이 오토닥을 사용하는 것은 <color_light_cyan>심각한 부상</color> 및 <color_light_cyan>다양한 내장 바이오닉 오작동</color>을 초래할 수 있습니다.\n  \
         제조사는 <color_light_green>정상 작동 중에 자동화된 바이오닉 설치를 보장합니다</color>.\n  \
         제조사는 <color_light_cyan>자동화된 바이오닉 제거를 보장하지 않습니다</color>.\n  \
         계속하면 당신이 위험을 감수하기로 택했고, 사고 발생시 본사에 법적 행동을 취하지 않을 것임을 이해한 것으로 간주됩니다.\n\n\
         이하 기술이 오토닥 설치에 관여합니다: 컴퓨터, 응급치료, 전자공학.",
        " WARNING: Operator missing\n \
         Using the Autodoc without an operator can lead to <color_light_cyan>serious injuries</color> and <color_light_cyan>various internal bionic malfunctions</color>.\n \
         Manufacturer <color_light_green>guarantees automated bionic installation in functional condition</color>.\n \
         Manufacturer <color_light_cyan>does not guarantee automated bionic uninstallation</color>.\n \
         By continuing with the operation you accept the risks and acknowledge that you will not take any legal actions against this facility in case of an accident.\n\n\
         The following skills affect autodoc installation: Computers, First Aid, and Electronics.",
    );
    let sign = " <color_yellow>/</color><color_red>!</color><color_yellow>\\</color>";
    let (first, warning) = warning.split_once('\n')?;
    let supplies = if language.korean() {
        format!("<color_white>잔여 부목 보유량:</color>\n 팔 부목: {arms}\n 다리 부목: {legs}")
    } else {
        format!(
            "<color_white>Internal supplies:</color>\n Arm splints: {arms}\n Leg splints: {legs}"
        )
    };
    examine::passage(
        &mut list,
        language,
        format!("{sign}<color_red>{first}</color>{sign}\n{warning}\n\n{supplies}"),
    );
    if world.bionics_enabled() {
        for (row, key, ko, en) in [
            (
                INSTALL,
                'i',
                "설치할 바이오닉 모듈 선택",
                "Choose Compact Bionic Module to install",
            ),
            (
                UNINSTALL,
                'u',
                "제거할 설치된 바이오닉 선택",
                "Choose installed bionic to uninstall",
            ),
        ] {
            option(&mut list, row, key, language.text(ko, en));
        }
    }
    for (job, key) in TREATMENTS {
        if let Some(offer) = jobs.iter().find(|o| o.job.id == job) {
            let (ko, en) = offer.job.name;
            option(&mut list, offer.row(), key, language.text(ko, en));
        }
    }
    list.action('.', tr("선택", "Select"));
    Some(list)
}

/// What the shower or the bathtub under the survivor offers.
fn washing(world: &World, at: Point) -> Vec<Offer> {
    if at != world.player() || world.wash_place(at).is_none() {
        return Vec::new();
    }
    let mut jobs = world.work_offers(Worker::Survivor, &Target::Here);
    let clean = jobs.iter().any(|o| o.job.id == "wash_clean");
    jobs.retain(|o| o.job.id == if clean { "wash_clean" } else { "wash_self" });
    jobs
}

fn wash(world: &World, at: Point, language: Language) -> Option<ListPanel> {
    let jobs = washing(world, at);
    if jobs.is_empty() {
        return None;
    }
    let place = world.wash_place(at)?;
    let tr = |ko, en| language.text(ko, en);
    let title = match place.bath {
        true => tr("욕조", "Bathtub"),
        false => tr("샤워 부스", "Shower Booth"),
    };
    let mut list = ListPanel::new(EXAMINE.id, title);
    for (offer, key) in jobs.iter().zip('1'..) {
        let pick = offer.order.pick.as_str();
        let label = if offer.job.id == "wash_clean" {
            tr("피 씻어내기", "Clean the blood away").to_owned()
        } else {
            let (ko, en) = match (pick.starts_with("warm"), place.cold) {
                (true, _) => ("따뜻한 물로 ", "warm "),
                (false, true) => ("차가운 물로 ", "cold "),
                _ => ("", ""),
            };
            let (what_ko, what_en) = match place.bath {
                true => ("목욕하기", "bath"),
                false => ("샤워하기", "shower"),
            };
            let soap = pick.ends_with("cleanse");
            let (and_ko, and_en) = match soap {
                true => (" 및 깨끗하게 씻기", " and cleanse yourself"),
                false => ("", ""),
            };
            if language.korean() {
                format!("{ko}{what_ko}{and_ko}")
            } else {
                format!("Take a {en}{what_en}{and_en}")
            }
        };
        option(&mut list, offer.row(), key, &label);
    }
    if place.bath {
        let label = tr("저장된 내용물 관리", "Manage stored contents");
        option(&mut list, STORED, '9', label);
    }
    list.action('.', tr("선택", "Select"));
    Some(list)
}

/// BN `smoker_options` and `quern_examine`. The list of what to insert is a
/// page of its own.
fn food(game: &Session, at: Point, jobs: &[Offer], language: Language) -> Option<ListPanel> {
    let world = &game.mission.world;
    if !matches!(
        world.examine_action(at),
        Some("smoker_options" | "quern_examine")
    ) {
        return None;
    }
    let state = world.food_station(at)?;
    let tr = |ko, en| language.text(ko, en);
    let find = |id: &str| jobs.iter().find(|o| o.job.id == id);
    let load = if state.mill {
        "mill_load"
    } else {
        "smoker_load"
    };
    // A mill without water or wind says so instead of its menu.
    let inspect = find(if state.mill {
        "mill_inspect"
    } else {
        "smoker_inspect"
    })?;
    if inspect.plan.is_err() {
        return None;
    }
    if loading(&game.panel) {
        let title = match state.mill {
            true => tr(
                "방아에 무엇을 넣습니까?",
                "Load mill with what kind of product?",
            ),
            false => tr(
                "훈제 선반에 무엇을 넣습니까?",
                "Load smoking rack with what kind of item?",
            ),
        };
        let mut list = ListPanel::new(EXAMINE.id, title);
        let keys = LETTERS.chars().map(Some).chain(std::iter::repeat(None));
        for (offer, key) in jobs.iter().filter(|o| o.job.id == load).zip(keys) {
            let name = offer.label.as_ref().map(|l| language.said(l));
            let mut row = PanelRow::new(offer.row(), [name.unwrap_or_default()]);
            row.shortcut = key;
            row.enabled = offer.plan.is_ok();
            if let Err(why) = &offer.plan {
                row.detail = language.said(why);
            }
            list.rows.push(row);
        }
        list.action('.', tr("선택", "Select"));
        return Some(list);
    }
    let title = match state.mill {
        true => tr("방아로 무엇을 할까요?", "What to do with the mill?"),
        false => tr(
            "훈제 선반으로 무엇을 하시겠습니까:",
            "What to do with the smoking rack:",
        ),
    };
    let mut list = ListPanel::new(EXAMINE.id, title);
    let mut add = |job: &str, key, enabled: bool, ko: &str, en: &str| {
        if let Some(offer) = find(job) {
            option(&mut list, offer.row(), key, language.text(ko, en));
            if let Some(row) = list.rows.last_mut() {
                row.enabled = enabled;
            }
        }
    };
    let free = format!("{:.2} L", state.free_ml as f64 / 1000.0);
    let (ko, en) = if state.free_ml == 0 && state.mill {
        (
            "방아질할 물품을 투입합니다… 방아가 가득찼습니다".to_owned(),
            "Insert products for milling… mill is full".to_owned(),
        )
    } else if state.mill {
        (
            format!("방아질할 물품을 투입합니다… 남은 용량은 {free} 입니다."),
            format!("Insert products for milling… remaining capacity is {free}"),
        )
    } else if state.free_ml == 0 {
        (
            "훈연할 물품을 넣습니다... 훈제 선반이 꽉 찼습니다.".to_owned(),
            "Insert items for smoking… smoking rack is full".to_owned(),
        )
    } else {
        (
            format!("훈연할 물품을 넣습니다... 선반의 남은 용량은 {free} 입니다."),
            format!("Insert items for smoking… remaining capacity is {free}"),
        )
    };
    let insert = PanelRow {
        shortcut: Some(if state.mill { 'p' } else { 'f' }),
        enabled: state.free_ml > 0 && find(load).is_some(),
        ..PanelRow::new(LOADING, [tr(&ko, &en)])
    };
    if state.mill {
        add("mill_inspect", 'i', true, "방아 살펴보기", "Inspect mill");
        if state.empty {
            add(
                "mill_start",
                'r',
                false,
                "고정대를 제거하고 방아질을 시작… 하려면, 우선 빻을 물품을 넣어주세요.",
                "Remove brake and start milling… insert some products for milling first",
            );
        } else {
            add(
                "mill_start",
                'r',
                true,
                "고정대를 제거하고 방아질 시작",
                "Remove brake and start milling",
            );
        }
        add(
            "mill_brake",
            'x',
            true,
            "방아에 고정대 끼우기",
            "Apply brake to mill",
        );
    } else {
        add(
            "smoker_inspect",
            'i',
            true,
            "훈제 선반 살펴보기",
            "Inspect smoking rack",
        );
        let short = state.needed.saturating_sub(state.charcoal);
        if state.empty {
            add(
                "smoker_start",
                'l',
                false,
                "불을 붙여 훈연을 시작합니다... 우선 훈연할 물품을 넣어야 합니다.",
                "Light up and start smoking… insert some items for smoking first",
            );
        } else if short > 0 {
            add(
                "smoker_start",
                'l',
                false,
                &format!("불을 붙여 훈연을 시작합니다... 목탄이 {short} 개 더 필요합니다."),
                &format!("Light up and start smoking… need extra {short} charges of charcoal"),
            );
        } else {
            add(
                "smoker_start",
                'l',
                true,
                "불 붙이고 훈연 시작하기",
                "Light up and start smoking",
            );
        }
        add(
            "smoker_quench",
            'x',
            true,
            "목탄에 붙은 불 끄기",
            "Quench burning charcoal",
        );
    }
    if !state.running {
        list.rows.push(insert);
    }
    let mut add = |job: &str, key, enabled: bool, ko: &str, en: &str| {
        if let Some(offer) = find(job) {
            option(&mut list, offer.row(), key, language.text(ko, en));
            if let Some(row) = list.rows.last_mut() {
                row.enabled = enabled;
            }
        }
    };
    add(
        "fold_furniture",
        'z',
        true,
        "훈제 선반 분해하기",
        "Disassemble the smoking rack",
    );
    add(
        "smoker_unload",
        'e',
        true,
        "훈제 선반에서 물품 빼내기",
        "Remove items from smoking rack",
    );
    add(
        "mill_unload",
        'e',
        true,
        "방아에서 내용물 제거",
        "Remove products from mill",
    );
    if find("smoker_fuel").is_some_and(|o| o.plan.is_ok()) {
        add(
            "smoker_fuel",
            'r',
            true,
            "목탄 보충하기",
            "Reload with charcoal",
        );
    } else {
        add(
            "smoker_fuel",
            'r',
            false,
            "목탄을 보충합니다… 하지만 갖고 있는 것이 없습니다",
            "Reload with charcoal… you don't have any",
        );
    }
    let coal = state.charcoal;
    let (ko, en) = match state.running {
        true => (
            format!("훈제 선반에서 초과된 목탄 {coal}개 끄집어내기"),
            format!("Rake out {coal} excess charges of charcoal from smoking rack"),
        ),
        false => (
            format!("훈제 선반에서 목탄 {coal}개 빼내기"),
            format!("Remove {coal} charges of charcoal from smoking rack"),
        ),
    };
    add("smoker_rake", 'c', true, &ko, &en);
    list.action('.', tr("선택", "Select"));
    Some(list)
}

fn loading(menu: &PanelMenu) -> bool {
    matches!(menu.pages.as_slice(), [_, page] if page.key == LOADING && page.row == LOADING)
}

pub(super) fn valid_loading(game: &Session, menu: &PanelMenu, at: Point) -> bool {
    loading(menu)
        && game
            .mission
            .world
            .food_station(at)
            .is_some_and(|s| !s.running)
}

/// BN `recycle_compactor` asks for the metal and then for the product. One
/// list shows both.
fn compactor(world: &World, at: Point, jobs: &[Offer], language: Language) -> Option<ListPanel> {
    if world.examine_action(at) != Some("recycle_compactor") {
        return None;
    }
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(
        EXAMINE.id,
        tr("어떤 금속을 재활용합니까?", "Recycle what metal?"),
    );
    let ready = jobs
        .iter()
        .filter(|o| o.job.id == "compactor_press")
        .filter_map(|o| Some((o, o.label.as_ref()?, o.plan.as_ref().ok()?)));
    for ((offer, label, plan), key) in ready.zip(LETTERS.chars()) {
        let about = plan.note.as_ref().map(|n| language.said(n));
        let row = format!("{}: {}", language.said(label), about.unwrap_or_default());
        option(&mut list, offer.row(), key, &row);
    }
    if list.rows.is_empty() {
        return None;
    }
    list.action('.', tr("선택", "Select"));
    Some(list)
}

fn managing(menu: &PanelMenu) -> bool {
    matches!(menu.pages.as_slice(), [_, page] if page.key == STORED && page.row == STORED)
}

pub(super) fn valid_managing(game: &Session, menu: &PanelMenu, at: Point) -> bool {
    managing(menu) && !washing(&game.mission.world, at).is_empty()
}

fn lift(game: &Session, at: Point, language: Language) -> Option<ListPanel> {
    let world = &game.mission.world;
    if world.examine_action(at) != Some("elevator") {
        return None;
    }
    let floors = game.mission.lift_floors(at);
    if floors.is_empty() {
        return None;
    }
    let mut list = ListPanel::new(
        EXAMINE.id,
        language.text(
            "가고 싶은 층을 선택하세요.",
            "Please select destination floor",
        ),
    );
    for (floor, letter) in floors.iter().zip(LETTERS.chars()) {
        // The id of a turned building ends in its direction.
        let data = world.map().catalog();
        let key = data
            .overmap_display(&floor.terrain)
            .map_or(floor.terrain.as_str(), |(key, _, _)| key);
        let name = language.named(data, Named::OvermapTerrain, key);
        let here = match floor.here {
            true => language.text(" (이 층)", " (this floor)"),
            false => "",
        };
        let label = format!("{:3}F {name}{here}", floor.z);
        list.rows.push(PanelRow {
            shortcut: Some(letter),
            enabled: !floor.here,
            ..PanelRow::new(FLOOR + (floor.z - LOWEST) as u64, [label])
        });
    }
    list.action('.', language.text("선택", "Select"));
    Some(list)
}

pub(super) fn list(
    game: &Session,
    at: Point,
    jobs: &[Offer],
    language: Language,
) -> Option<ListPanel> {
    let world = &game.mission.world;
    autodoc(world, at, jobs, language)
        .or_else(|| wash(world, at, language).filter(|_| !managing(&game.panel)))
        .or_else(|| lift(game, at, language))
        .or_else(|| food(game, at, jobs, language))
        .or_else(|| compactor(world, at, jobs, language))
        .or_else(|| nanofab::list(game, jobs, language))
}

/// The recorded ride. The controls and the floor are part of the command.
pub(super) fn ride(game: &mut Session, selected: u64) -> Result<Step> {
    let (floor, square) = (selected >> 48, selected & ((1 << 48) - 1));
    let Some(Key::Square(at)) = Key::read(square) else {
        anyhow::bail!("no elevator controls");
    };
    let world = &game.mission.world;
    ensure!(
        game.mission.scenario_world()
            && super::adjacent(world.player(), at)
            && world.examine_action(at) == Some("elevator"),
        "those controls are out of reach"
    );
    let z = i8::try_from(floor)? + LOWEST;
    ensure!(
        game.mission
            .lift_floors(at)
            .iter()
            .any(|f| f.z == z && !f.here),
        "the elevator does not stop there"
    );
    game.mission.ride_lift(z)?;
    Ok(Step::Then(After::Map))
}

impl Session<'_> {
    /// What the machine says before its menu. True when nothing else follows.
    pub(super) fn examine_station(&mut self, at: Point) -> Result<bool> {
        let world = &self.mission.world;
        if let Some(place) = world.wash_place(at) {
            if at == world.player() {
                // BN says why the menu is so short.
                let jobs = washing(world, at);
                if let Some(Err(why)) = (place.bloody > 0)
                    .then(|| world.work_offers(Worker::Survivor, &Target::Here))
                    .filter(|_| !jobs.is_empty())
                    .into_iter()
                    .flatten()
                    .find(|o| o.job.id == "wash_self")
                    .map(|o| o.plan)
                {
                    self.observe_message(super::Message::new(super::Tone::Plain, &why.ko, &why.en));
                }
                return Ok(false);
            }
            let (ko, en) = match place.bath {
                true => ("욕조", "bathtub"),
                false => ("샤워기", "shower"),
            };
            self.examine_message(
                &format!("{ko} 타일 이내에 서있어야 사용할 수 있습니다."),
                &format!("You need to stand on the {en} tile to use it."),
            );
            self.pickup_after_examine(at)?;
            return Ok(true);
        }
        match world.examine_action(at).unwrap_or_default() {
            "intercom" => {
                if let Some(id) = world.intercom_speaker(at) {
                    self.cancel();
                    return self.talk_with(id).map(|()| true);
                }
                self.examine_message("대답이 없습니다.", "No one responds.");
            }
            "fault" => self.examine_message(
                "이 벽은 완벽한 수직이며, 단단한 돌로 된 벽에 이상하게 뒤틀린 구멍이 안으로 쭉 뚫려 있습니다. \
                 이 구멍은 인간 형태의 모양이지만 팔다리가 비정상적으로 길고 뒤틀려 있습니다.",
                "This wall is perfectly vertical.  Odd, twisted holes are set in it, leading as far back into the solid rock as you can see.  \
                 The holes are humanoid in shape, but with long, twisted, distended limbs.",
            ),
            "autodoc" => {
                let Some(station) = world.autodoc(at) else {
                    return Ok(false);
                };
                if station.patient {
                    return Ok(false);
                }
                if station.couch {
                    self.examine_message(
                        "연결된 쇼파에 환자 찾을 수 없음. 수술 불가. 종료 중.",
                        "No patient found located on the connected couches.  Operation impossible.  Exiting.",
                    );
                } else {
                    self.examine_message(
                        "연결된 쇼파 찾을 수 없음. 수술 불가. 종료 중.",
                        "No connected couches found.  Operation impossible.  Exiting.",
                    );
                }
            }
            "elevator" => {
                if world.lift_locked(at) {
                    self.examine_message(
                        "제어판 화면이 깜박이더니 굵은 붉은 글씨로 \"미인가\"가 표시됩니다.",
                        "The control panels' screen flashes before displaying \"UNAUTHORIZED\" in bold red letters.",
                    );
                } else if self.mission.lift_floors(at).is_empty() {
                    self.dead_lift();
                } else {
                    return Ok(false);
                }
            }
            "nanofab" => {
                if !self.lacks_templates(at) {
                    return Ok(false);
                }
            }
            "autoclave_empty" => {
                let unsterile = world.instances().any(|it| world.nonsterile_cbm(it.id));
                if !unsterile || self.begin_powers().is_err() {
                    self.examine_message(
                        "멸균 처리할 장치가 없습니다.",
                        "You don't have any devices to sterilize.",
                    );
                } else {
                    self.powers.page = PowersPage::Sterilize;
                    return Ok(true);
                }
            }
            _ => return Ok(false),
        }
        self.pickup_after_examine(at)?;
        Ok(true)
    }

    /// BN says how the wash starts, and with which soap.
    fn tell_wash(&mut self, at: Point, pick: &str) {
        let world = &self.mission.world;
        let Some(place) = world.wash_place(at) else {
            return;
        };
        let (warm_ko, warm_en) = match (pick.starts_with("warm"), place.cold) {
            (true, _) => ("따뜻한 물로 ", "warm "),
            (false, true) => ("차가운 물로 ", "cold "),
            _ => ("", ""),
        };
        let (what_ko, what_en) = match place.bath {
            true => ("목욕을", "bath"),
            false => ("샤워를", "shower"),
        };
        let soap = place.soap.filter(|_| pick.ends_with("cleanse"));
        let name = soap.map(|kind| Language::En.item_name_of(world, kind).to_owned());
        let (with_ko, with_en) = name.map_or_else(Default::default, |name| {
            let ko = Language::korean_names(&name);
            (format!("{ko}(을)를 이용해 "), format!(" with {name}"))
        });
        self.observe_message(super::Message::new(
            super::Tone::Good,
            &format!("{with_ko}{warm_ko}{what_ko} 시작합니다."),
            &format!("You start taking a {warm_en}{what_en}{with_en}."),
        ));
    }

    fn dead_lift(&mut self) {
        self.examine_message(
            "승강기가 반응하지 않습니다.",
            "The elevator does not respond.",
        );
    }

    pub(super) fn station_choice(
        &mut self,
        at: Point,
        jobs: &[Offer],
        menu: &ListPanel,
        row: u64,
        action: char,
    ) -> Result<()> {
        let row = menu
            .rows
            .iter()
            .find(|r| match action {
                '.' => r.id == row,
                key => r.shortcut == Some(key),
            })
            .filter(|r| r.enabled)
            .context("choose an operation")?
            .id;
        if let Some(page) = match row {
            INSTALL => Some(PowersPage::Install),
            UNINSTALL => Some(PowersPage::Remove),
            _ => None,
        } {
            self.begin_powers()?;
            self.powers.page = page;
            return Ok(());
        }
        if row == STORED {
            self.panel.pages.push(Page { key: row, row });
            self.panel.row = None;
            return self.examine_keg(at);
        }
        if row == LOADING {
            self.panel.pages.push(Page { key: row, row });
            self.panel.row = food(self, at, jobs, Language::En)
                .and_then(|menu| menu.rows.iter().find(|r| r.enabled).map(|r| r.id));
            return Ok(());
        }
        if self.insert_template(at, jobs, row)? {
            return Ok(());
        }
        let washing = washing(&self.mission.world, at);
        if let Some(offer) = jobs.iter().chain(&washing).find(|o| o.row() == row) {
            if offer.job.id == "nanofab" {
                return self.fabricate(at, jobs, offer);
            }
            if let Err(reason) = &offer.plan {
                self.examine_message(&Language::korean_names(&reason.ko), &reason.en);
                return Ok(());
            }
            if offer.job.id == "wash_self" {
                self.tell_wash(at, &offer.order.pick);
            }
            self.examine_work(at, offer)?;
            if offer.job.id == "autodoc_blood" && self.panel().is_none() {
                self.open_panel(blood::PANEL.id)?;
            }
            return Ok(());
        }
        let floor = row.checked_sub(FLOOR).context("no such operation")?;
        if !self.mission.world.on_lift() {
            self.examine_message(
                "먼저 승강기 위에 올라서세요.",
                "Stand on the elevator first.",
            );
            return Ok(());
        }
        let selected = floor << 48 | Key::Square(at).id();
        match self.begin(EXAMINE.id, selected, Deed::Act('l')) {
            Err(error) => match error.downcast_ref::<crt_core::LiftBlocked>() {
                Some(blocked) => {
                    let said = levels::blocked_lift(blocked);
                    self.cancel();
                    self.announce(Notice::Kept(said));
                    Ok(())
                }
                None => Err(error),
            },
            done => done,
        }
    }
}
