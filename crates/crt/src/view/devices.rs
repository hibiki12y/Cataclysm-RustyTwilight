//! What the player reads of the devices that act at once, and what a running
//! radio or noise emitter lets the survivor hear.

use crt_core::{
    DeviceDenial, DeviceLine, DeviceNote, Direction, Point, RadioSignal, RadioWords, Reception,
    World,
};
use unicode_width::UnicodeWidthChar;

use super::{names::said_languages, panels::wrap, Language};
use crate::{messages::Message, view::marks::Tone};

/// BN `RADIO_PER_TURN`: the columns of a message that one turn brings.
const PER_TURN: usize = 25;
const WRONG_NARROW: &str = "abcdefghijklmnopqrstuvwxyz";
/// The signs of BN's Korean translation of its wide gibberish.
const WRONG_WIDE: &str = "유일하게아무나트롤을저질러도용서가되는문장여기서낙서를할수있다";

/// BN's `direction_name`. None is the place itself.
pub(crate) fn way(language: Language, way: Option<Direction>) -> &'static str {
    use Direction::*;
    let (ko, en) = match way {
        None => ("가운데", "center"),
        Some(North) => ("북쪽", "north"),
        Some(NorthEast) => ("북동쪽", "northeast"),
        Some(East) => ("동쪽", "east"),
        Some(SouthEast) => ("남동쪽", "southeast"),
        Some(South) => ("남쪽", "south"),
        Some(SouthWest) => ("남서쪽", "southwest"),
        Some(West) => ("서쪽", "west"),
        Some(NorthWest) => ("북서쪽", "northwest"),
    };
    language.text(ko, en)
}

fn temperature(celsius: f32) -> String {
    format!("{celsius:.1}°C")
}

/// BN `weather_forecast`. Its Korean translation gives the values in another
/// order than the text takes them, so CRT has its own sentences.
fn forecast(language: Language, world: &World) -> String {
    // CRT gives the cities of a new world no names. This is BN's sign for
    // a station without one.
    let city = "#####";
    let mut text = String::new();
    if let Some(now) = world.weather() {
        let warmth = temperature(world.local_temperature_c().unwrap_or(now.temperature_c));
        let sky = language.weather_name(&now.id);
        text = language
            .text(
                &format!("{city} 날씨 정보\n현재 {warmth}, {sky}입니다.\n이후 "),
                &format!("for {city}:\nCurrently {warmth}, {sky}.\nLater "),
            )
            .to_owned();
    }
    for (i, period) in world.radio_forecast().iter().enumerate() {
        // BN counts the weekdays from a Thursday.
        let (ko, en) = [
            ("일요일", "Sunday"),
            ("월요일", "Monday"),
            ("화요일", "Tuesday"),
            ("수요일", "Wednesday"),
            ("목요일", "Thursday"),
            ("금요일", "Friday"),
            ("토요일", "Saturday"),
        ][((period.days + 4) % 7) as usize];
        let name = language.text(ko, en);
        let day = match (i, period.is_day) {
            (0, true) => language.text("금일 주간", "today").to_owned(),
            (0, false) => language.text("금일 야간", "tonight").to_owned(),
            (_, true) => name.to_owned(),
            (_, false) => format!("{name} {}", language.text("밤", "Night")),
        };
        let sky = language.weather_name(&period.weather);
        let (high, low) = (temperature(period.high_c), temperature(period.low_c));
        text.push_str(language.text(
            &format!("{day}의 날씨는 {sky}, 기온은 {high}에서 {low} 사이입니다.\n"),
            &format!("{day}, between {high} and {low}, {sky}.\n"),
        ));
    }
    text
}

/// The whole message of a station.
fn broadcast(language: Language, world: &World, words: RadioWords) -> String {
    let text = match words {
        RadioWords::Archive(place) => {
            let text = world.radio_archive(place);
            return language.radio_archive(text).to_owned();
        }
        RadioWords::Weather => return forecast(language, world),
        RadioWords::Shelter([x, y]) => (
            format!("여기는 자동화 긴급 피난처 발신기 {x}{y}입니다. 물자, 편의시설과 피난처가 있습니다."),
            format!("This is automated emergency shelter beacon {x}{y}.  Supplies, amenities and shelter are stocked."),
        ),
        RadioWords::Camp([x, y]) => (
            format!("이곳은 FEMA 캠프 {x}{y}입니다. 물자는 한정되어 있으니 추가적인 식품, 음료, 잠자리를 가져오시기 바랍니다. 이곳은 FEMA 캠프 {x}{y}입니다. 국가 지정 장기 피난처입니다."),
            format!("This is FEMA camp {x}{y}.  Supplies are limited, please bring supplemental food, water, and bedding.  This is FEMA camp {x}{y}.  A designated long-term emergency shelter."),
        ),
        RadioWords::Probe => (
            "이 메시지를 들을 수 있다면, 021XC 에의 정찰기가 정상적으로 작동하고 있는 것입니다.".to_owned(),
            "If you can hear this message, the probe to 021XC is functioning correctly.".to_owned(),
        ),
    };
    language.text(&text.0, &text.1).to_owned()
}

/// BN `obscure_message`: a lost sign is `#` in its width, a wrong one becomes
/// a random sign of the same width.
fn obscured(text: &str, mut reception: impl FnMut() -> Reception) -> String {
    let mut shown = String::with_capacity(text.len());
    for sign in text.chars() {
        let reception = reception();
        let wide = match sign.width() {
            Some(1) => false,
            Some(2) => true,
            _ => {
                shown.push(sign);
                continue;
            }
        };
        match reception {
            Reception::Clear => shown.push(sign),
            Reception::Lost => shown.push_str(if wide { "##" } else { "#" }),
            Reception::Wrong(pick) => {
                let signs = if wide { WRONG_WIDE } else { WRONG_NARROW };
                let count = signs.chars().count() as u64;
                shown.extend(signs.chars().nth((pick % count) as usize));
            }
        }
    }
    shown
}

/// The piece of the message that this turn brings.
fn received(language: Language, world: &World, signal: &RadioSignal, turn: u64) -> String {
    let text = broadcast(language, world, signal.words);
    let text = obscured(&text, signal.reception(turn));
    let pieces: Vec<_> = text
        .trim_end()
        .split('\n')
        .flat_map(|line| wrap(line, PER_TURN))
        .collect();
    let piece = &pieces[(turn % pieces.len() as u64) as usize];
    language
        .text(&format!("라디오: {piece}"), &format!("radio: {piece}"))
        .to_owned()
}

/// BN `sounds::process_sound_markers` for one sound.
fn sound(language: Language, world: &World, from: Point, what: &str) -> String {
    let ends = what.ends_with(['.', '!', '?', '…']);
    let what = format!("{what}{}", if ends { "" } else { "." });
    let here = world.player();
    let text = if from == here {
        (
            format!("{what} 소리가 주변에서 들렸습니다."),
            format!("From your position you hear {what}"),
        )
    } else if world.can_see(from) {
        (
            format!("{what} 소리를 들었습니다."),
            format!("You hear {what}"),
        )
    } else {
        let toward = way(language, crt_core::look_bearing(here, from));
        (
            format!("{toward}에서 {what} 소리가 들립니다"),
            format!("From the {toward} you hear {what}"),
        )
    };
    language.text(&text.0, &text.1).to_owned()
}

/// The message of a sound that a running device made in the last action.
pub(super) fn heard(world: &World, note: &DeviceNote) -> Message {
    let text = |language: Language| match note {
        DeviceNote::Radio { from, signal, turn } => {
            let what = match signal {
                Some(signal) => received(language, world, signal, *turn),
                None => language
                    .text("라디오: 치이이이이이익.", "Radio: Kssssssssssssh.")
                    .to_owned(),
            };
            sound(language, world, *from, &what)
        }
        DeviceNote::Emitter { from } => {
            let what = language.text("삐삐삐이이이삐이이이익!", "KXSHHHHRRCRKLKKK!");
            sound(language, world, *from, what)
        }
    };
    let tone = match note {
        DeviceNote::Radio { .. } => Tone::Plain,
        DeviceNote::Emitter { .. } => Tone::Warn,
    };
    Message::new(tone, &text(Language::Ko), &text(Language::En))
}

/// Why a device does nothing, in BN's words.
pub(crate) fn refused(world: &World, item: u64, denial: DeviceDenial) -> (String, String) {
    let named = |ko: &str, en: &str| {
        let name = |language: Language| {
            let kind = world.instance(item).map(|it| it.kind);
            kind.map_or("", |kind| super::names::said_name(language, world, kind))
        };
        (
            ko.replace("{}", name(Language::Ko)),
            en.replace("{}", name(Language::En)),
        )
    };
    let (ko, en) = match denial {
        DeviceDenial::NeedsCharges(n) => {
            return (
                format!("충전량이 {n} 이상 필요합니다."),
                format!(
                    "Needs at least {n} charge{}.",
                    if n == 1 { "" } else { "s" }
                ),
            )
        }
        DeviceDenial::Mounted => (
            "탑승 중에는 할 수 없습니다.",
            "You cannot do that while mounted.",
        ),
        DeviceDenial::NoRoom => {
            return named(
                "{}을(를) 펼치기엔 공간이 부족합니다.",
                "There's no room to unfold the {}.",
            )
        }
        DeviceDenial::NoRadio => (
            "사용 가능한 라디오가 있어야 신호 방향을 확인할 수 있다.",
            "Must have an active radio to check for signal direction.",
        ),
        DeviceDenial::NotTuned => (
            "라디오 주파수를 조정하지 않으면 방향을 찾을 수 없습니다.",
            "You can't find the direction if your radio isn't tuned.",
        ),
    };
    (ko.to_owned(), en.to_owned())
}

/// The messages of a device that acted. None when BN says nothing.
pub(crate) fn acted(world: &World, lines: &[DeviceLine]) -> Option<Message> {
    let words = |language: Language| -> String {
        let one = |line: &DeviceLine| one_line(language, world, line);
        lines.iter().map(one).collect::<Vec<_>>().join(" ")
    };
    let warns = lines.iter().any(|line| {
        matches!(
            line,
            DeviceLine::Vortex | DeviceLine::Whirl | DeviceLine::GooPit
        )
    });
    let tone = if warns { Tone::Warn } else { Tone::Plain };
    let [ko, en] = said_languages().map(words);
    let message = Message::new(tone, &ko, &en);
    (!lines.is_empty()).then_some(message)
}

fn one_line(language: Language, world: &World, line: &DeviceLine) -> String {
    let (ko, en) = match line {
        DeviceLine::RadioOn => ("라디오를 켰습니다.", "You turn the radio on."),
        DeviceLine::RadioOff => ("라디오가 꺼졌다.", "The radio dies."),
        DeviceLine::EmitterOn => (
            "소음 발생기를 작동시켰다.",
            "You turn the noise emitter on.",
        ),
        DeviceLine::EmitterOff => (
            "소음 발생기를 끄자 지옥 같은 소음이 멈췄다.",
            "The infernal racket dies as the noise emitter turns off.",
        ),
        DeviceLine::Signal(toward) => {
            let toward = way(language, *toward);
            return language
                .text(
                    &format!("신호가 {toward} 방향에서 가장 강한 것 같습니다."),
                    &format!("The signal seems strongest to the {toward}."),
                )
                .to_owned();
        }
        DeviceLine::Anchored => (
            "기묘한 내부의 힘을 느낍니다.",
            "You feel a strange, inwards force.",
        ),
        DeviceLine::Vortex => ("바람이 소용돌이칩니다...", "Air swirls all over…"),
        DeviceLine::Whirl => (
            "한순간 바람이 당신을 휘감아 불었습니다.",
            "Air swirls around you for a moment.",
        ),
        DeviceLine::Howl => (
            "낮게 울려퍼지는 울부짖음이 들립니다.",
            "You hear a low-pitched echoing howl.",
        ),
        DeviceLine::NothingHappens => ("아무 일도 일어나지 않았습니다.", "Nothing happens."),
        DeviceLine::GooTakes(kind) => {
            let name = language.monster_name_by_id(world.map().catalog(), kind);
            return language
                .text(
                    &format!("용기에서 검은 오물이 튀어나와 {name}을(를) 덮칩니다!"),
                    &format!("Black goo emerges from the canister and envelopes a {name}!"),
                )
                .to_owned();
        }
        DeviceLine::Unfolded(id) => {
            let vehicle = world.vehicle(*id);
            let name = vehicle.map_or_else(Default::default, |v| language.vehicle_name(world, v));
            return language
                .text(
                    &format!("공들여 {name}을(를) 펼쳐, 탈 수 있게 준비합니다."),
                    &format!("You painstakingly unfold the {name} and make it ready to ride."),
                )
                .to_owned();
        }
        DeviceLine::GooLives => (
            "살아 움직이는 검은 오물이 용기에서 튀어나옵니다!",
            "Living black goo emerges from the canister!",
        ),
        DeviceLine::GooPit => (
            "근처 오물 구덩이에서 무언가가 형체를 이룬다.",
            "A nearby splatter of goo forms into a goo pit.",
        ),
    };
    language.text(ko, en).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: a lost sign keeps its width and a wrong one stays in its script.
    /// Why: BN `obscure_message` must not break the lines of a Korean text.
    /// How: spoil a mixed text with a fixed reception for each sign.
    #[test]
    fn a_bad_signal_keeps_the_width_of_the_text() {
        let all = |reception: Reception| obscured("a 가\nb", move || reception);
        assert_eq!(all(Reception::Clear), "a 가\nb");
        assert_eq!(all(Reception::Lost), "####\n#");
        assert_eq!(all(Reception::Wrong(27)), format!("bb{}\nb", wide(27)));
    }

    fn wide(pick: usize) -> String {
        let count = WRONG_WIDE.chars().count();
        WRONG_WIDE.chars().nth(pick % count).unwrap().to_string()
    }
}
