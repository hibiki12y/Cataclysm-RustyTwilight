//! The one-time notices of the row below the objective.

use crt_core::MechAction;

use super::{fit_name, marks::Tone, Language, Place, View};
use crate::{
    client::Refused,
    controls::{Notice, Session},
    messages::Message,
    mission::Mission,
    translate::Tongue,
};

/// One notice in the language of the view.
pub(super) type Told = (Tone, String);

pub(super) fn told(tone: Tone, text: impl Into<String>) -> Told {
    (tone, text.into())
}

impl Session<'_> {
    /// Show the notice of the action that was just recorded. The next key
    /// takes it off the screen, but a save keeps its words until the next
    /// recorded action. A save made at once then opens with the same row, and
    /// a replay writes the same bytes whatever the player looked at since.
    /// The answer to a key that did nothing is only a `notice`.
    pub(crate) fn announce(&mut self, notice: Notice) {
        let [(tone, ko), (_, en)] = [Tongue::message_korean(), Language::En].map(|language| {
            let color = false;
            View { language, color }.notice(&self.mission, &notice)
        });
        self.announced = Some(Message::new(tone, ko.trim_start(), en.trim_start()));
        self.notice = Some(notice);
    }
}

impl View {
    /// The answer to a refused command. Its text never comes from an error.
    pub(crate) fn refusal(&self, kind: Refused) -> Told {
        let tr = |ko, en| self.language.text(ko, en);
        told(
            Tone::Warn,
            match kind {
                Refused::NotNow => tr(" 지금은 할 수 없습니다.", " You cannot do that now."),
                Refused::Unreachable => tr(
                    " 아는 지형에 이동 가능한 칸을 선택하세요.",
                    " Choose a reachable tile on known terrain.",
                ),
                Refused::WalkStopped => tr(
                    " 이동 중지. 앞쪽 상황을 확인하세요.",
                    " Walk stopped. Check the way ahead.",
                ),
                Refused::Slot => tr(
                    " 저장 슬롯을 사용할 수 없습니다.",
                    " The save slot cannot be used.",
                ),
                Refused::Text => tr(
                    " 이 입력은 받을 수 없습니다.",
                    " That entry is not accepted.",
                ),
                Refused::Gone => tr(
                    " 목록이 바뀌었습니다. 다시 고르세요.",
                    " The list has changed. Choose again.",
                ),
                Refused::NothingToGrab => {
                    tr(" 붙잡을 것이 없습니다!", " There's nothing to grab there!")
                }
                Refused::NoVehicleToGrab => tr(
                    " 주변에 잡을 수 있는 차량이 없습니다.",
                    " No vehicle is close enough to grab.",
                ),
                Refused::NoWayDown => tr(
                    " 여기에는 내려갈 계단이나 사다리가 없습니다.",
                    " No stairs or ladders lead down from here.",
                ),
                Refused::NoWayUp => tr(
                    " 여기에는 올라갈 계단이나 사다리가 없습니다.",
                    " No stairs or ladders lead up from here.",
                ),
                Refused::ReadOnly => tr(
                    " 관전자 모드에서는 조작할 수 없습니다.",
                    " Watch mode is read-only.",
                ),
            },
        )
    }

    /// The words of a notice. They start with the margin of the row.
    pub(super) fn notice(&self, game: &Mission, notice: &Notice) -> Told {
        let tr = |ko, en| self.language.text(ko, en);
        match *notice {
            Notice::Kept(ref message) => told(
                message.tone(),
                format!(" {}", message.display(&game.world, self.language)),
            ),
            Notice::Saved => told(Tone::Good, tr(" 저장했습니다.", " Game saved.")),
            Notice::MaskPrepared { worn } => told(
                Tone::Good,
                if worn {
                    tr(" 필터를 준비했습니다.", " Mask filter ready.")
                } else {
                    tr(
                        " 필터를 준비했습니다. 마스크를 착용하세요.",
                        " Filter ready. Wear the mask for protection.",
                    )
                },
            ),
            Notice::AnimalWork(report) => self.animal_work_feedback(report, Place::Screen(0)),
            Notice::AnimalWorkCancelled => told(
                Tone::Warn,
                tr(" 동물 작업을 취소했습니다.", " Animal work cancelled."),
            ),
            Notice::CraftAbandoned { spilled } => told(
                Tone::Warn,
                if spilled {
                    tr(
                        " 작업을 포기했습니다. 액체는 버렸습니다.",
                        " Work abandoned. The liquid is lost.",
                    )
                } else {
                    tr(" 작업을 포기했습니다.", " Work abandoned.")
                },
            ),
            Notice::BuildAbandoned => told(
                Tone::Warn,
                tr(" 건설을 포기했습니다.", " Construction abandoned."),
            ),
            Notice::RobotCard(card) => match card.item {
                None => told(
                    Tone::Warn,
                    format!(
                        " {}{}",
                        self.language.security_card(card.card),
                        tr("가 있어야 작동합니다.", " required to activate it.")
                    ),
                ),
                Some(_) if card.mech => told(
                    Tone::Good,
                    tr(
                        " 기체가 깨어나 조종석을 열었습니다.",
                        " The mech whirs to life for a pilot.",
                    ),
                ),
                Some(_) => told(
                    Tone::Good,
                    tr(
                        " 로봇이 당신을 따라오기 시작합니다.",
                        " The robot begins to follow you.",
                    ),
                ),
            },
            Notice::RobotDeployed(robot) => told(
                if robot.friendly {
                    Tone::Good
                } else {
                    Tone::Danger
                },
                format!(
                    " {} · HP {}",
                    if robot.pet {
                        tr("반려 로봇을 배치했습니다", "Pet robot deployed")
                    } else if robot.friendly {
                        tr("우호 로봇을 배치했습니다", "Friendly robot deployed")
                    } else {
                        tr("로봇이 적대로 깨어났습니다!", "The robot turned hostile!")
                    },
                    robot.hp
                ),
            ),
            Notice::NoGunToClean => told(
                Tone::Warn,
                tr(" 손볼 총이 없습니다.", " There is no gun to clean or mend."),
            ),
            Notice::RobotBlocked => told(
                Tone::Warn,
                tr(
                    " 로봇을 놓을 빈칸이 없습니다.",
                    " No free square for the robot.",
                ),
            ),
            Notice::RobotShutdown { item } => told(
                Tone::Good,
                format!(
                    " {}{}",
                    tr("로봇을 껐습니다: ", "Robot deactivated: "),
                    fit_name(self.item(game, item).1, 34)
                ),
            ),
            Notice::RobotAmmo {
                item,
                count,
                unloaded,
            } => told(
                Tone::Good,
                format!(
                    " {}{} ×{count}",
                    if unloaded {
                        tr("탄약 회수: ", "Unloaded: ")
                    } else {
                        tr("장전: ", "Reloaded: ")
                    },
                    fit_name(self.item(game, item).1, 34)
                ),
            ),
            Notice::RobotAmmoRefused { full } => told(
                Tone::Warn,
                if full {
                    tr(
                        " 로봇의 무기가 이미 가득 찼습니다.",
                        " The robot's weapons are already fully loaded.",
                    )
                } else {
                    tr(
                        " 장전할 호환 탄약이 없습니다.",
                        " You don't have compatible ammo to reload it.",
                    )
                },
            ),
            Notice::BotPayment(pay) if pay.minutes == 0 => told(
                Tone::Warn,
                tr(
                    " 지금은 친선 관계를 연장할 수 없습니다.",
                    " You cannot extend the friendship now.",
                ),
            ),
            Notice::BotPayment(pay) => told(
                Tone::Good,
                format!(
                    "{}{}{}",
                    tr(" 친선이 깊어져 ", " Friendship grows: it follows you for "),
                    self.language.friendship_time(pay.pet_seconds.unwrap_or(0)),
                    tr(" 동안 따라옵니다.", ".")
                ),
            ),
            Notice::MechBattery(change) => told(
                Tone::Good,
                match change {
                    MechAction::Insert(_) => {
                        tr(" 로봇에 배터리를 장착했습니다.", " Mech battery installed.")
                    }
                    MechAction::Remove => tr(
                        " 배터리를 발밑에 놓았습니다.",
                        " Battery placed at your feet.",
                    ),
                },
            ),
            Notice::PetPlay(report) => self.play_feedback(report),
            Notice::PetTraining(report) => self.training_feedback(report),
            Notice::PetMeal(outcome) => self.meal_feedback(outcome),
            Notice::PetArmor(action) => told(Tone::Good, self.language.armor_feedback(action)),
            Notice::PetStashCancelled => told(
                Tone::Warn,
                tr(
                    " 가방 보관 작업을 취소했습니다.",
                    " Pet transfer cancelled.",
                ),
            ),
            Notice::PetStashProgress(report) => self.stash_progress(report),
            Notice::PetStash { stored, skipped } => told(
                if skipped == 0 { Tone::Good } else { Tone::Warn },
                format!(
                    " {} {stored}   {} {skipped}",
                    tr("가방에 넣은 묶음", "Stacks stored"),
                    tr("제외", "Skipped")
                ),
            ),
            Notice::PetBag(action) => told(Tone::Good, self.language.bag_feedback(action)),
            Notice::PetLeash(action) => told(Tone::Good, self.language.leash_feedback(action)),
            Notice::PetRenamed => told(Tone::Good, tr(" 이름을 바꿨습니다.", " Name changed.")),
            Notice::PetPushed { moved: true } => told(
                Tone::Good,
                tr(" 한 칸 밀어냈습니다.", " Pushed one tile away."),
            ),
            Notice::PetPushed { moved: false } => told(
                Tone::Warn,
                tr(
                    " 밀었지만 움직이지 않았습니다.",
                    " Pushed, but it stayed in place.",
                ),
            ),
            Notice::PetOrders { docile } => told(
                Tone::Good,
                if docile {
                    tr(" 전투 중단을 명령했습니다.", " Ordered to ignore enemies.")
                } else {
                    tr(" 전투 재개를 명령했습니다.", " Ordered to engage enemies.")
                },
            ),
            Notice::DogWhistle { responded: 0 } => told(
                Tone::Warn,
                tr(
                    " 호루라기에 반응한 개가 없습니다.",
                    " No dogs responded to the whistle.",
                ),
            ),
            Notice::DogWhistle { responded } => told(
                Tone::Good,
                format!(
                    " {} {responded}",
                    tr("호루라기에 반응한 개", "Dogs responding to whistle")
                ),
            ),
            Notice::SaveFailed => told(
                Tone::Danger,
                tr(
                    " 저장 실패. 기존 저장 유지(복구 파일·권한 확인).",
                    " Save failed. Previous save kept; check recovery/path.",
                ),
            ),
            Notice::SectorGate => unreachable!("drawn from the map"),
            Notice::FuseHolds => told(
                Tone::Danger,
                tr(
                    " 폭발 전에는 구역을 이동할 수 없습니다.",
                    " You cannot change maps until the blast.",
                ),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        checkpoint,
        client::tests::{campaign, checkout, encode},
        mission::CampaignRules,
        view::{MIN_COLS, MIN_ROWS},
    };
    use serde_json::{json, Value};

    fn frames(game: &Session) -> Vec<String> {
        let mut frames = Vec::new();
        for language in [Language::Ko, Language::En] {
            let color = true;
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                frames.push(View { language, color }.frame(game, cols, rows));
            }
        }
        frames
    }

    /// Announce notices of every colour, with numbers and with the name of an
    /// item, then save and load. The loaded game has to draw the same frames.
    /// A free key takes the notice off both screens and changes neither save,
    /// and the next action forgets it. The answer to a key that did nothing
    /// and the words of the client about a save are never saved.
    #[test]
    fn a_loaded_game_shows_the_notice_of_its_last_action() {
        let (data, maps) = checkout();
        let mut game = campaign(CampaignRules::default(), None);
        game.key('.').unwrap();
        let (plain, bytes) = (frames(&game), encode(&game));
        for notice in [Notice::Saved, Notice::SaveFailed, Notice::RobotBlocked] {
            game.notice = Some(notice);
            assert!(encode(&game) == bytes);
        }
        let item = data.item_kind("light_battery_cell").unwrap();
        for notice in [
            Notice::PetRenamed,
            Notice::PetPushed { moved: false },
            Notice::PetMeal(crt_core::PetFeedingOutcome::Stolen),
            Notice::PetStash {
                stored: 3,
                skipped: 1,
            },
            Notice::DogWhistle { responded: 12 },
            Notice::RobotShutdown { item },
            Notice::RobotAmmo {
                item,
                count: 80,
                unloaded: true,
            },
        ] {
            game.announce(notice.clone());
            let saved = encode(&game);
            let mut copy = checkpoint::decode_with_maps(&saved, data, maps).unwrap();
            let shown = frames(&copy);
            assert!(shown == frames(&game) && shown != plain, "{notice:?}");
            for game in [&mut copy, &mut game] {
                assert!(encode(game) == saved, "{notice:?}");
                game.key(';').unwrap();
                game.key(';').unwrap();
                assert!(frames(game) == plain && encode(game) == saved);
            }
            copy.key('.').unwrap();
            assert!(copy.announced.is_none() && copy.notice.is_none());
        }
    }

    /// Sign a save again after each edit, so that only the check of the
    /// notice can refuse it. Releases before 0.208.0 never wrote one.
    #[test]
    fn a_wrong_notice_in_a_save_is_refused() {
        let (data, maps) = checkout();
        let mut game = campaign(CampaignRules::DeathBlasts, None);
        game.announce(Notice::PetRenamed);
        let saved: Value = serde_json::from_slice(&encode(&game)).unwrap();
        let loads = |version: Option<&str>, notice: Value| {
            let mut file = saved.clone();
            if let Some(version) = version {
                file["game"]["version"] = json!(version);
            }
            let state = file["game"]["state"].as_object_mut().unwrap();
            if notice.is_null() {
                state.remove("notice");
            } else {
                state["notice"] = notice;
            }
            checkpoint::signed(file)
                .is_ok_and(|bytes| checkpoint::decode_with_maps(&bytes, data, maps).is_ok())
        };
        let good = json!({"tone": "good", "ko": "가", "en": "a"});
        assert!(loads(None, good.clone()));
        assert!(loads(Some("0.207.0"), Value::Null));
        assert!(!loads(Some("0.207.0"), good));
        for text in ["", "a\u{1b}[31m", &"x".repeat(4000)] {
            assert!(!loads(
                None,
                json!({"tone": "good", "ko": "가", "en": text})
            ));
        }
        assert!(!loads(None, json!({"tone": "loud", "ko": "가", "en": "a"})));
    }
}
