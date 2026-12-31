//! The device row of each lamp that shines to one side (number 99): it shows
//! the direction and turns the lamp toward a square.

use anyhow::{bail, Context, Result};
use crt_core::vehicles::Vehicle;

use super::{fittings::said, Deed, Device, DeviceRow, Step};
use crate::{mission::Mission, view::Language};

pub(super) const HEADLIGHT: Device = Device {
    number: 99,
    moving: false,
    mounts: |game, v| {
        let lamps = game.world.lamp_aims(v.id);
        lamps.into_iter().map(|(part, _)| Some(part)).collect()
    },
    row,
    act,
};

fn row(game: &Mission, v: &Vehicle, part: Option<usize>, lang: Language) -> DeviceRow {
    let lamps = game.world.lamp_aims(v.id);
    let angle = lamps.iter().find(|&&(i, _)| Some(i) == part);
    // From the east toward the south.
    let names = [
        ("동", "E"),
        ("남동", "SE"),
        ("남", "S"),
        ("남서", "SW"),
        ("서", "W"),
        ("북서", "NW"),
        ("북", "N"),
        ("북동", "NE"),
    ];
    let state = angle.map_or(("없음", "none"), |&(_, angle)| {
        names[(usize::from(angle) * 2 + 45) / 90 % 8]
    });
    let part = part.and_then(|part| v.parts.get(part));
    DeviceRow {
        name: part.map_or_else(String::new, |p| {
            lang.vehicle_part_name(&game.world, &p.part).to_string()
        }),
        state: lang.text(state.0, state.1).to_owned(),
        detail: lang
            .text(
                "비출 방향의 칸을 고릅니다",
                "Choose a square in the direction of the light",
            )
            .to_owned(),
        enabled: angle.is_some(),
    }
}

fn act(game: &mut Mission, vehicle: u32, part: Option<usize>, deed: &Deed) -> Result<Step> {
    let part = part.context("a lamp is a part")?;
    match deed {
        Deed::Act('.') => Ok(Step::Square {
            from: game.world.player(),
        }),
        Deed::Square(at) => {
            said(game.world.aim_lamp(vehicle, part, *at))?;
            Ok(Step::Changed)
        }
        _ => bail!("no such action"),
    }
}
