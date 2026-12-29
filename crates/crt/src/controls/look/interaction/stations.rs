//! The menus of the big machines: BN `iexamine::autodoc`, `elevator` and
//! `autoclave_empty`. Their work runs through the usual jobs and windows.
use anyhow::{ensure, Context, Result};
use crt_core::{work::Offer, Named, Point, World};

use super::{
    examine, Deed, Key, Language, ListPanel, Page, PanelMenu, Session, Step, Target, Worker,
    EXAMINE,
};
use crate::{
    controls::{levels, panels::After, powers::blood, Notice, PowersPage},
    view::panels::PanelRow,
};

const INSTALL: u64 = examine::TAKE + 20;
const UNINSTALL: u64 = examine::TAKE + 21;
/// The liquid in a bathtub, which has the menu of a keg.
const STORED: u64 = examine::TAKE + 22;
/// The floors follow, from -10 to 10.
const FLOOR: u64 = examine::TAKE + 40;
const LOWEST: i8 = -10;
/// BN MENU_AUTOASSIGN.
const LETTERS: &str = "1234567890abcdefghijk";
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
        "경고: 작업자 없음\n\n\
         적절한 조작자 없이 오토닥을 사용하는 것은 심각한 부상 및 다양한 내장 바이오닉 오작동을 초래할 수 있습니다.\n\
         제조사는 정상 작동 중에 자동화된 바이오닉 설치를 보장합니다.\n\
         제조사는 자동화된 바이오닉 제거를 보장하지 않습니다.\n\
         계속하면 당신이 위험을 감수하기로 택했고, 사고 발생시 본사에 법적 행동을 취하지 않을 것임을 이해한 것으로 간주됩니다.\n\n\
         이하 기술이 오토닥 설치에 관여합니다: 컴퓨터, 응급치료, 전자공학.",
        "WARNING: Operator missing\n\n\
         Using the Autodoc without an operator can lead to serious injuries and various internal bionic malfunctions.\n\
         Manufacturer guarantees automated bionic installation in functional condition.\n\
         Manufacturer does not guarantee automated bionic uninstallation.\n\
         By continuing with the operation you accept the risks and acknowledge that you will not take any legal actions against this facility in case of an accident.\n\n\
         The following skills affect autodoc installation: Computers, First Aid, and Electronics.",
    );
    let supplies = match language {
        Language::Ko => format!("잔여 부목 보유량:\n팔 부목: {arms}\n다리 부목: {legs}"),
        _ => format!("Internal supplies:\nArm splints: {arms}\nLeg splints: {legs}"),
    };
    examine::passage(&mut list, language, format!("{warning}\n\n{supplies}"));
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
            option(&mut list, row, key, tr(ko, en));
        }
    }
    for (job, key) in TREATMENTS {
        if let Some(offer) = jobs.iter().find(|o| o.job.id == job) {
            let (ko, en) = offer.job.name;
            option(&mut list, offer.row(), key, tr(ko, en));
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
            match language {
                Language::Ko => format!("{ko}{what_ko}{and_ko}"),
                _ => format!("Take a {en}{what_en}{and_en}"),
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
        let name = language.named(world.map().catalog(), Named::OvermapTerrain, &floor.terrain);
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
                    return self.start_distant_talk(id).map(|()| true);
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
                        "제어판 화면이 깜박이더니 굵은 붉은 글씨로 \"UNAUTHORIZED\"라고 표시됩니다.",
                        "The control panels' screen flashes before displaying \"UNAUTHORIZED\" in bold red letters.",
                    );
                } else if self.mission.lift_floors(at).is_empty() {
                    self.dead_lift();
                } else {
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
        let washing = washing(&self.mission.world, at);
        if let Some(offer) = jobs.iter().chain(&washing).find(|o| o.row() == row) {
            if let Err(reason) = &offer.plan {
                self.examine_message(&reason.ko, &reason.en);
                return Ok(());
            }
            self.examine_work(at, offer)?;
            if offer.job.id == "autodoc_blood" && self.panel().is_none() {
                self.open_panel(blood::PANEL.id)?;
            }
            return Ok(());
        }
        let floor = row.checked_sub(FLOOR).context("no such operation")?;
        if !self.mission.world.on_lift() {
            self.dead_lift();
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
