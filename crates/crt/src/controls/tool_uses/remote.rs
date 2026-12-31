//! BN `iuse::remoteveh`: take or drop the control of a vehicle in range.

use super::screens::Screen;
use crate::{
    controls::panels::{After, Step},
    messages::Message,
    view::marks::Tone,
};

/// The choices of the first page.
const TAKE: u64 = 1;
const STOP: u64 = 2;
/// A vehicle, above the choices.
const VEHICLE: u64 = 1 << 20;

pub(super) const SCREEN: Screen = Screen {
    refused: |world, _| {
        let none = world.remote_vehicle().is_none() && world.remote_targets().is_empty();
        none.then(|| {
            (
                "가능한 차량 없음.".to_owned(),
                "No vehicle available.".to_owned(),
            )
        })
    },
    page: |page| {
        let (world, language) = (page.world, page.language);
        if page.target == TAKE {
            page.title("접속할 차량을 선택하세요.", "Select vehicle to access");
            for id in world.remote_targets() {
                let vehicle = world.vehicle(id)?;
                page.cells(
                    VEHICLE + u64::from(id),
                    [language.vehicle_name(world, vehicle)],
                );
                page.term(language.vehicle_model(world, vehicle));
            }
            return Some(());
        }
        page.title(
            "원격 조종으로 무엇을 합니까?",
            "What to do with remote vehicle control:",
        );
        if world.remote_vehicle().is_some() {
            page.row(STOP, "차량 조종 멈추기", "Stop controlling the vehicle.");
        } else {
            page.row(TAKE, "차량 조종권 획득", "Take control of a vehicle.");
        }
        Some(())
    },
    choose: |game, pick| {
        let world = &mut game.mission.world;
        match pick.target {
            TAKE => return pick.open(TAKE),
            STOP => {
                let id = world.remote_vehicle();
                world.stop_remote_control(anyhow::Context::context(id, "no remote vehicle")?)?;
            }
            target => {
                let id = target
                    .checked_sub(VEHICLE)
                    .and_then(|id| u32::try_from(id).ok());
                let id = anyhow::Context::context(id, "no such vehicle")?;
                world.start_remote_control(id, pick.item)?;
                game.tell(Message::new(
                    Tone::Good,
                    "차량의 조종간을 붙잡습니다.",
                    "You take control of the vehicle.",
                ));
            }
        }
        Ok(Step::Then(After::Map))
    },
};
