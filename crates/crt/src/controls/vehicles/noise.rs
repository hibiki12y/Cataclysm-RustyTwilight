//! The horn, the stereo and the chimes in the list of devices. All belong to
//! the whole vehicle and work while it moves.
use super::*;
use crt_core::vehicles::{Ready, Speaker};

fn refusal(ready: Ready, lang: Language) -> Option<&'static str> {
    match ready {
        Ready::Yes => None,
        Ready::NoPower => Some(lang.text("전력 없음", "no power")),
        Ready::Unreachable => Some(lang.text("조종 장치가 멂", "controls too far")),
        Ready::Locked => Some(lang.text("잠김", "locked")),
    }
}

/// One entry for the whole vehicle, or none.
fn whole(there: bool) -> Vec<Option<usize>> {
    there.then_some(None).into_iter().collect()
}

fn pressed(deed: &Deed) -> Result<()> {
    ensure!(*deed == Deed::Act('.'), "no such action");
    Ok(())
}

pub(super) const HORN: Device = Device {
    number: 161,
    moving: true,
    mounts: |game, v| whole(game.world.vehicle_horn(v.id).is_some()),
    row: |game, v, _, lang| {
        let horn = game.world.vehicle_horn(v.id).expect("a mounted horn");
        DeviceRow {
            name: lang.text("경적", "Horn").into(),
            state: refusal(horn.ready, lang)
                .map_or_else(|| format!("{} dB", horn.volume), str::to_owned),
            detail: lang
                .text("주변의 적을 부릅니다.", "Calls enemies nearby.")
                .into(),
            enabled: horn.ready == Ready::Yes,
        }
    },
    act: |game, id, _, deed| {
        pressed(deed)?;
        game.world.honk_horn(id)?;
        Ok(Step::Changed)
    },
};

fn speaker_row(
    game: &Mission,
    v: &Vehicle,
    kind: Speaker,
    lang: Language,
    name: &str,
    detail: &str,
) -> DeviceRow {
    let state = game
        .world
        .vehicle_speaker(v.id, kind)
        .expect("a mounted loudspeaker");
    let shown = match refusal(state.ready, lang) {
        Some(reason) => reason.to_owned(),
        None if state.on => format!("{} {} W", lang.text("켜짐", "on"), state.watts),
        None => lang.text("꺼짐", "off").to_owned(),
    };
    DeviceRow {
        name: name.into(),
        state: shown,
        detail: detail.into(),
        enabled: state.ready == Ready::Yes,
    }
}

fn switch(game: &mut Mission, id: u32, kind: Speaker, deed: &Deed) -> Result<Step> {
    pressed(deed)?;
    game.world.switch_speaker(id, kind)?;
    Ok(Step::Changed)
}

pub(super) const STEREO: Device = Device {
    number: 162,
    moving: true,
    mounts: |game, v| whole(game.world.vehicle_speaker(v.id, Speaker::Stereo).is_some()),
    row: |game, v, _, lang| {
        speaker_row(
            game,
            v,
            Speaker::Stereo,
            lang,
            lang.text("오디오", "Stereo"),
            lang.text(
                "음악이 주변의 적을 부릅니다.",
                "The music calls enemies nearby.",
            ),
        )
    },
    act: |game, id, _, deed| switch(game, id, Speaker::Stereo, deed),
};

pub(super) const CHIMES: Device = Device {
    number: 163,
    moving: true,
    mounts: |game, v| whole(game.world.vehicle_speaker(v.id, Speaker::Chimes).is_some()),
    row: |game, v, _, lang| {
        speaker_row(
            game,
            v,
            Speaker::Chimes,
            lang,
            lang.text("확성기 음악", "Chimes"),
            lang.text(
                "멜로디가 주변의 적을 부릅니다.",
                "The melody calls enemies nearby.",
            ),
        )
    },
    act: |game, id, _, deed| switch(game, id, Speaker::Chimes, deed),
};
