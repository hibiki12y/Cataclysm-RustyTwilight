//! Weather, personal exposure and visible hazards share the simulation's
//! calendar. A forecast is a read-only query, never a step of the world.

use crt_core::{FieldKind, Point, RadiationProtection, Scan, World, MOVES_PER_TURN};
use unicode_width::UnicodeWidthStr;

#[cfg(any(test, feature = "graphics"))]
use super::marks::Tone;
use super::{fit_name, Language, View, AMBER, DANGER, DIM, MINT, PALE, RUST, WATER};
use crate::mission::Mission;

impl Language {
    fn thermal_part(self, part: crt_core::ThermalPart) -> &'static str {
        use crt_core::ThermalPart::*;
        match part {
            Torso => self.text("몸통", "Torso"),
            Head => self.text("머리", "Head"),
            ArmL => self.text("왼팔", "L arm"),
            ArmR => self.text("오른팔", "R arm"),
            HandL => self.text("왼손", "L hand"),
            HandR => self.text("오른손", "R hand"),
            LegL => self.text("왼다리", "L leg"),
            LegR => self.text("오른다리", "R leg"),
            FootL => self.text("왼발", "L foot"),
            FootR => self.text("오른발", "R foot"),
            Mouth => self.text("입", "Mouth"),
        }
    }
    fn weather_name(self, id: &str) -> &str {
        match id {
            "clear" => self.text("맑음", "Clear"),
            "sunny" => self.text("쾌청", "Sunny"),
            "cloudy" => self.text("흐림", "Cloudy"),
            "light_drizzle" => self.text("이슬비", "Light drizzle"),
            "drizzle" => self.text("가랑비", "Drizzle"),
            "rain" => self.text("비", "Rain"),
            "heavy_rain" => self.text("폭우", "Heavy rain"),
            "thunder" => self.text("천둥", "Thunder"),
            "lightning" => self.text("뇌우", "Lightning"),
            "acid_drizzle" => self.text("약한 산성비", "Acid drizzle"),
            "acid_rain" => self.text("산성비", "Acid rain"),
            "light_flurries" => self.text("약한 눈발", "Light flurries"),
            "flurries" => self.text("눈발", "Flurries"),
            "snowing" => self.text("눈", "Snow"),
            "snowstorm" => self.text("눈보라", "Snowstorm"),
            _ => id,
        }
    }

    pub(super) fn field_name(self, kind: FieldKind) -> &'static str {
        match kind {
            FieldKind::Fire => self.text("불", "Fire"),
            FieldKind::Smoke => self.text("연기", "Smoke"),
            FieldKind::ToxicGas => self.text("독가스", "Toxic gas"),
            FieldKind::NuclearGas => self.text("방사성 가스", "Nuclear gas"),
            FieldKind::Web => self.text("거미줄", "Web"),
            FieldKind::FungalHaze => self.text("균류 안개", "Fungal haze"),
            FieldKind::FungicidalGas => self.text("살균 가스", "Fungicidal gas"),
            FieldKind::Bile => self.text("담즙", "Bile"),
            FieldKind::Milk => self.text("우유 웅덩이", "Spilled milk"),
            FieldKind::Acid => self.text("산성 액체", "Acid"),
            FieldKind::Electricity => self.text("전류", "Electricity"),
            FieldKind::Water => self.text("물웅덩이", "Water puddle"),
            FieldKind::ColdAir => self.text("냉기", "Cold air"),
            FieldKind::Fog => self.text("안개", "Fog"),
        }
    }
}

fn symbol(kind: FieldKind) -> (u8, char) {
    match kind {
        FieldKind::Fire => (DANGER, '▲'),
        FieldKind::Smoke => (PALE, '≋'),
        FieldKind::ToxicGas => (MINT, '☠'),
        FieldKind::NuclearGas => (AMBER, '☢'),
        FieldKind::Web => (PALE, '}'),
        FieldKind::FungalHaze => (MINT, '≋'),
        FieldKind::FungicidalGas => (PALE, '8'),
        FieldKind::Bile => (AMBER, '%'),
        FieldKind::Milk => (PALE, '~'),
        FieldKind::Acid => (MINT, '5'),
        FieldKind::Electricity => (AMBER, '9'),
        FieldKind::Water => (WATER, '~'),
        FieldKind::ColdAir => (WATER, '&'),
        FieldKind::Fog => (PALE, '~'),
    }
}

/// The picture of a field for a client with tiles. `glyph` stands in when
/// the tileset has neither `id` nor `fallback`.
#[cfg(any(test, feature = "graphics"))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    pub id: &'static str,
    pub fallback: Option<&'static str>,
    pub glyph: char,
    pub tone: Tone,
}

#[cfg(any(test, feature = "graphics"))]
pub(crate) fn field_look(kind: FieldKind) -> Look {
    let (id, glyph, tone) = match kind {
        FieldKind::Fire => ("fd_fire", '▲', Tone::Danger),
        FieldKind::Smoke => ("fd_smoke", '≋', Tone::Plain),
        FieldKind::ToxicGas => ("fd_toxic_gas", '☠', Tone::Good),
        FieldKind::NuclearGas => ("fd_nuke_gas", '☢', Tone::Warn),
        FieldKind::Web => ("fd_web", '}', Tone::Plain),
        FieldKind::FungalHaze => ("fd_fungal_haze", '≋', Tone::Good),
        FieldKind::FungicidalGas => ("fd_fungicidal_gas", '8', Tone::Plain),
        FieldKind::Acid => ("fd_acid", '5', Tone::Good),
        FieldKind::Electricity => ("fd_electricity", '9', Tone::Warn),
        FieldKind::Water => ("fd_water", '~', Tone::Good),
        FieldKind::Bile => ("fd_bile", '%', Tone::Warn),
        FieldKind::Milk => ("fd_milk", '~', Tone::Plain),
        FieldKind::ColdAir => ("fd_cold_air2", '&', Tone::Good),
        FieldKind::Fog => ("fd_fog", '~', Tone::Plain),
    };
    // BN's field definition uses tear gas as the fallback for older tilesets.
    let fallback = (kind == FieldKind::FungicidalGas).then_some("fd_tear_gas");
    Look {
        id,
        fallback,
        glyph,
        tone,
    }
}

impl View {
    pub(super) fn field_marker(&self, world: &World, p: Point, visible: bool) -> Option<String> {
        if !visible || p == world.player() {
            return None;
        }
        let (kind, _) = world
            .fields_at(p)
            .max_by_key(|(k, n)| (*k == FieldKind::Fire, *n, *k))?;
        let (color, mark) = symbol(kind);
        Some(self.paint(color, mark))
    }

    /// Tell of the thunder or lightning that came during the last action.
    pub(super) fn storm_line(&self, game: &Mission, cols: u16) -> Option<String> {
        let report = game.world.storm_report()?;
        let (_, spent) = game.last?;
        let start = game.world.elapsed_moves().saturating_sub(spent);
        let during = |second: Option<u64>| {
            second.is_some_and(|second| second * u64::from(MOVES_PER_TURN) > start)
        };
        let tr = |ko, en| self.language.text(ko, en);
        let (color, text) = if during(report.lightning) {
            (
                AMBER,
                tr(
                    "  번개가 번쩍이며 주위를 밝힙니다!",
                    "  A flash of lightning illuminates your surroundings!",
                ),
            )
        } else if during(report.thunder) {
            (
                WATER,
                tr(
                    "  멀리서 천둥소리가 들립니다.",
                    "  You hear a distant rumble of thunder.",
                ),
            )
        } else {
            return None;
        };
        Some(self.paint(color, fit_name(text, cols.into())))
    }

    pub(super) fn weather_hint(&self, world: &World, room: usize) -> Option<String> {
        let weather = world.weather()?;
        let info = if let Some((kind, level)) = world
            .fields_at(world.player())
            .max_by_key(|(k, n)| (*k == FieldKind::Fire, *n, *k))
        {
            format!(
                "{} {} {level}",
                symbol(kind).1,
                self.language.field_name(kind)
            )
        } else {
            format!(
                "{} {:.0}°C",
                self.language.weather_name(&weather.id),
                world.local_temperature_c().unwrap_or(weather.temperature_c)
            )
        };
        let full = format!("   # {info}");
        let short = self.language.text("   # 날씨", "   # weather");
        if full.width() <= room {
            Some(full)
        } else if short.width() <= room {
            Some(short.into())
        } else {
            None
        }
    }

    pub(super) fn weather_panel(&self, game: &Mission, cols: u16) -> Vec<String> {
        let world = &game.world;
        let now = world.weather().expect("weather enabled");
        let body = world.exposure().expect("exposure enabled");
        let tr = |ko, en| self.language.text(ko, en);
        let width = usize::from(cols.saturating_sub(4));
        let line = |text: &str| format!("  {}", fit_name(text, width));
        let rule = self.paint(DIM, line(&"─".repeat(width.min(72))));
        let shelter = if world.sheltered(world.player()) {
            tr("지붕 아래", "Sheltered")
        } else {
            tr("야외", "Outdoors")
        };
        let fields = world
            .fields_at(world.player())
            .map(|(kind, n)| format!("{} {n}", symbol(kind).1))
            .collect::<Vec<_>>()
            .join("  ");
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!(
                    "{}   {}   {shelter}",
                    tr("날씨와 노출", "WEATHER & EXPOSURE"),
                    tr("일시 정지", "PAUSED")
                )),
            ),
            self.paint(
                if now.acidic { DANGER } else { WATER },
                line(&format!(
                    "{}   {:.1}°C   {} {}%   {} hPa",
                    self.language.weather_name(&now.id),
                    world.local_temperature_c().unwrap_or(now.temperature_c),
                    tr("습도", "RH"),
                    now.humidity,
                    now.pressure_hpa
                )),
            ),
            line(&format!(
                "{} {} km/h  {}°   {} {}/4",
                tr("바람", "Wind"),
                now.wind_kmh,
                now.wind_degrees,
                tr("강수", "Precipitation"),
                now.precipitation
            )),
            line(&format!(
                "{} {:+}   {} −{}   {} +{}",
                tr("광량", "Light"),
                now.light_modifier,
                tr("소음", "Sound"),
                now.sound_attenuation,
                tr("산포", "Dispersion"),
                now.ranged_penalty
            )),
            rule.clone(),
            line(&format!(
                "{} {:.2}°C   {} {}%   {} −{}",
                tr("체온", "Body"),
                f32::from(body.body_temp_centi_c) / 100.,
                tr("젖음", "Wet"),
                body.wetness,
                tr("속도", "Speed"),
                body.speed_penalty()
            )),
            line(&format!(
                "{} {}   {} {}   {} {}",
                tr("방사선", "Radiation"),
                body.radiation,
                tr("연기", "Smoke"),
                body.smoke,
                tr("중독", "Poison"),
                body.poison
            )),
            self.paint(
                if fields.is_empty() { MINT } else { DANGER },
                line(&format!(
                    "{}   {}",
                    tr("현 위치", "Here"),
                    if fields.is_empty() {
                        tr("위험 물질 없음", "No active fields")
                    } else {
                        &fields
                    }
                )),
            ),
            rule.clone(),
            self.paint(
                AMBER,
                line(tr(
                    "시간별 예보    시각      날씨 · 기온 · 풍속",
                    "Forecast       Time      Weather · Temp · Wind",
                )),
            ),
        ];
        if let Some(parts) = &body.parts {
            let coldest = parts.iter().min_by_key(|p| p.centi_c).expect("body parts");
            let hottest = parts.iter().max_by_key(|p| p.centi_c).expect("body parts");
            let risk = parts
                .iter()
                .max_by_key(|p| (p.frostbite_timer, p.recovering))
                .expect("body parts");
            let status = if risk.recovering {
                tr("동상 회복 중", "Rewarming")
            } else if risk.frostbite() == 2 {
                tr("동상", "Frostbite")
            } else if risk.frostbite() == 1 {
                tr("경도 동상", "Frostnip")
            } else if risk.frostbite_timer > 0 {
                tr("동상 위험", "Frost risk")
            } else if parts[0].cold() > 0 {
                tr("저체온", "Hypothermia")
            } else if hottest.hot() > 0 {
                tr("과열", "Overheating")
            } else if coldest.cold() > 0 {
                tr("추위", "Cold")
            } else {
                tr("정상", "Normal")
            };
            let affected = if risk.frostbite_timer > 0 {
                risk
            } else if hottest.hot() > coldest.cold() {
                hottest
            } else {
                coldest
            };
            let protection = world.thermal_clothing().expect("enabled")[affected.part as usize];
            lines[4] = line(&format!(
                "{} {} {:.1}°C  {} {} {:.1}°C",
                tr("최저", "Min"),
                self.language.thermal_part(coldest.part),
                f32::from(coldest.centi_c) / 100.,
                tr("최고", "Max"),
                self.language.thermal_part(hottest.part),
                f32::from(hottest.centi_c) / 100.
            ));
            lines[8] = self.paint(
                if affected.cold() > 0 || affected.hot() > 0 || risk.frostbite_timer > 0 {
                    AMBER
                } else {
                    MINT
                },
                line(&format!(
                    "{} · {status}  {} {}%  {} {}",
                    self.language.thermal_part(affected.part),
                    tr("젖음", "Wet"),
                    affected.wetness,
                    tr("보온", "Warmth"),
                    protection.warmth
                )),
            );
        }
        if world.radiation_enabled() {
            let protection = match world.radiation_protection() {
                RadiationProtection::Immune => tr("차단", "Shielded"),
                RadiationProtection::Resistant => tr("저항 ¼", "Resist ¼"),
                RadiationProtection::None => tr("보호 없음", "Unshielded"),
            };
            let mut hints = Vec::new();
            if let Some(cost) = world.scan_cost(Scan::Ground) {
                hints.push(format!("{} −{cost}", tr("G 지면 S 몸", "G ground S body")));
            }
            if let Some(cost) = world.scan_cost(Scan::Implant) {
                hints.push(format!("{} −{cost}J", tr("B 체내", "B implant")));
            }
            if hints.is_empty() {
                hints.push(tr("측정기와 전력 필요", "Need a powered meter").into());
            }
            lines.insert(8, line(&format!("☢ {protection}  {}", hints.join("  "))));
            if let Some(reading) = world.radiation_reading() {
                let level = reading.level;
                let text = match reading.scan {
                    Scan::Ground => format!(
                        "{} {level} mSv/h  ({},{})",
                        tr("지면", "Ground"),
                        reading.position.x,
                        reading.position.y
                    ),
                    Scan::Body => format!(
                        "{} {level} mSv   {} {} mSv",
                        tr("몸", "Body"),
                        tr("물품", "Items"),
                        reading.items.unwrap_or_default()
                    ),
                    Scan::Implant => format!("{} {level} mSv", tr("체내 선량계", "Dosimeter")),
                };
                lines.insert(
                    9,
                    self.paint(
                        if level > 0 { AMBER } else { MINT },
                        line(&format!("{}  {text}", tr("최근", "Last"))),
                    ),
                );
            }
        }
        for entry in game.forecast() {
            let hours = entry.hours;
            let time = entry.at.reading;
            let forecast = entry.weather;
            lines.push(line(&format!(
                "+{hours}h   {:02}:{:02}   {}  {:.1}°C  {} km/h",
                time.hour,
                time.minute,
                self.language.weather_name(&forecast.id),
                forecast.temperature_c,
                forecast.wind_kmh
            )));
        }
        if let Some(protection) = world.environmental_protection() {
            lines.push(line(&format!(
                "{}  {} {}  {} {}",
                tr("환경 방호", "Protection"),
                tr("입", "Mouth"),
                protection.mouth,
                tr("눈", "Eyes"),
                protection.eyes,
            )));
        } else {
            lines.push(rule);
        }
        let mut contact = Vec::new();
        if world.hazard_fields_enabled() {
            if let Some(fungus) = world.fungal_infection() {
                contact.push(format!(
                    "{} {} · {}s · −{}",
                    tr("균류 감염", "Fungal infection"),
                    fungus.intensity,
                    fungus.seconds,
                    body.fungal_penalty
                ));
            } else if body.fungal_penalty > 0 {
                contact.push(format!(
                    "{} −{}",
                    tr("균류 감염", "Fungal infection"),
                    body.fungal_penalty
                ));
            }
            let corrosion = crt_core::ThermalPart::ALL
                .into_iter()
                .map(|p| world.corrosion_seconds(p))
                .max()
                .unwrap_or(0);
            if corrosion > 0 {
                contact.push(format!("{} {corrosion}s", tr("부식", "Corrosion")));
            }
            for (kind, _) in world.fields_at(world.player()) {
                let level = world.field_exposure(kind);
                let name = self.language.field_name(kind);
                if level == 0 {
                    contact.push(format!("{name} {}", tr("차단", "blocked")));
                } else {
                    contact.push(format!("{name} {level}"));
                }
            }
        }
        if contact.is_empty() {
            lines.push(line(tr(
                "▲ 불   ≋ 연기   ☠ 독가스   ☢ 방사성 가스",
                "▲ Fire   ≋ Smoke   ☠ Toxic gas   ☢ Nuclear gas",
            )));
        } else {
            lines.push(line(&format!(
                "{}  {}",
                tr("노출", "Exposure"),
                contact.join(" · ")
            )));
        }
        lines.push(line(tr(
            "# / Esc 닫기   P 저장   R 재시작   Q 종료",
            "# / Esc back   P save   R restart   Q quit",
        )));
        lines
    }
}
