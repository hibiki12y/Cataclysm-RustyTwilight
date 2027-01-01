//! Weather, personal exposure and visible hazards share the simulation's
//! calendar. A forecast is a read-only query, never a step of the world.

use crt_core::{FieldKind, Point, RadiationProtection, Scan, World, MOVES_PER_TURN};
use unicode_width::UnicodeWidthStr;

use super::marks::Tone;
use super::{fit_name, Language, View, AMBER, DANGER, DIM, MINT, PALE, RUST, WATER};
use crate::{controls::Session, mission::Mission};

impl Language {
    fn thermal_part(self, part: crt_core::ThermalPart) -> &'static str {
        use crt_core::ThermalPart::*;
        match part {
            Torso => self.text("상체", "Torso"),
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
    pub(super) fn weather_name(self, id: &str) -> &str {
        match id {
            "clear" => self.text("맑음", "Clear"),
            "sunny" => self.text("쨍쨍함", "Sunny"),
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
            "flurries" => self.text("가랑눈", "Flurries"),
            "snowing" => self.text("눈", "Snow"),
            "snowstorm" => self.text("눈보라", "Snowstorm"),
            _ => id,
        }
    }

    pub(crate) fn field_name(self, kind: FieldKind) -> &'static str {
        match kind {
            FieldKind::Fire => self.text("화염", "Fire"),
            FieldKind::Smoke => self.text("연기", "Smoke"),
            FieldKind::ToxicGas => self.text("독가스", "Toxic gas"),
            FieldKind::NuclearGas => self.text("방사성 가스", "Nuclear gas"),
            FieldKind::Web => self.text("거미줄", "Web"),
            FieldKind::FungalHaze => self.text("균류 안개", "Fungal haze"),
            FieldKind::FungicidalGas => self.text("살균 가스", "Fungicidal gas"),
            FieldKind::Bile => self.text("담즙", "Bile"),
            FieldKind::Milk => self.text("우유 웅덩이", "Spilled milk"),
            FieldKind::Acid => self.text("강산", "Acid"),
            FieldKind::Electricity => self.text("전류", "Electricity"),
            FieldKind::Water => self.text("물웅덩이", "Water puddle"),
            FieldKind::ColdAir => self.text("냉기", "Cold air"),
            FieldKind::Fog => self.text("안개", "Fog"),
            FieldKind::PhysicalStatic => self.text("물리적 정전기", "Physical static"),
            FieldKind::Blood => self.text("핏자국", "Blood"),
            FieldKind::GibsFlesh => self.text("살점", "Scraps of flesh"),
            FieldKind::GibsVeggy => self.text("잎과 줄기 조각", "Shredded plants"),
            FieldKind::Slime => self.text("점액 자국", "Slime trail"),
            FieldKind::AcidWater => self.text("산성수", "Acid water"),
            FieldKind::Sap => self.text("수액", "Sap"),
            FieldKind::Sludge => self.text("오물 자국", "Sludge"),
            FieldKind::Foamcrete => self.text("발포 콘크리트", "Foamcrete"),
            FieldKind::TearGas => self.text("최루 가스", "Tear gas"),
            FieldKind::GasVent => self.text("독가스 분출구", "Gas vent"),
            FieldKind::TindalosRift => self.text("모난 일렁임", "Angular ripple"),
            FieldKind::FireVent => self.text("화염 분출구", "Fire vent"),
            FieldKind::Shadow => self.text("그림자", "Shadow"),
            FieldKind::FlameBurst => self.text("불기둥", "Flame burst"),
            FieldKind::PollenTriffid => self.text("트리피드 꽃가루", "Triffid pollen"),
            FieldKind::Fatigue => self.text("기이한 일렁임", "Odd ripple"),
            FieldKind::PushItems => self.text("물건 밀림", "Pushed items"),
            FieldKind::ShockVent => self.text("전격 분출구", "Shock vent"),
            FieldKind::AcidVent => self.text("산성 분출구", "Acid vent"),
            FieldKind::Plasma => self.text("플라스마", "Plasma"),
            FieldKind::Laser => self.text("레이저 빛", "Laser glimmer"),
            FieldKind::Spotlight => self.text("조명", "Spotlight"),
            FieldKind::Dazzling => self.text("눈부신 빛", "Dazzling light"),
            FieldKind::BloodVeggy => self.text("식물 즙", "Plant sap"),
            FieldKind::BloodInsect => self.text("벌레 피", "Bug blood"),
            FieldKind::BloodInvertebrate => self.text("혈림프", "Hemolymph"),
            FieldKind::GibsInsect => self.text("키틴 조각", "Chitin shards"),
            FieldKind::GibsInvertebrate => self.text("끈적한 살점", "Gooey scraps"),
            FieldKind::Cigsmoke => self.text("담배 연기", "Tobacco smoke"),
            FieldKind::Weedsmoke => self.text("대마 연기", "Pot smoke"),
            FieldKind::Bluntsmoke => self.text("시가 대마 연기", "Blunt smoke"),
            FieldKind::Cracksmoke => self.text("크랙 연기", "Crack smoke"),
            FieldKind::Methsmoke => self.text("필로폰 연기", "Meth smoke"),
            FieldKind::TindalosGas => self.text("소용돌이 안개", "Swirling fog"),
            FieldKind::Bees => self.text("벌 떼", "Bees"),
            FieldKind::Incendiary => self.text("소이 연기", "Incendiary smoke"),
            FieldKind::RelaxGas => self.text("이완 가스", "Relaxing gas"),
            FieldKind::SwampGas => self.text("늪 가스", "Swamp gas"),
            FieldKind::ColdAir1 => self.text("냉기 1단계", "Cold air 1"),
            FieldKind::ColdAir3 => self.text("냉기 3단계", "Cold air 3"),
            FieldKind::ColdAir4 => self.text("냉기 4단계", "Cold air 4"),
            FieldKind::HotAir1 => self.text("열기 1단계", "Hot air 1"),
            FieldKind::HotAir2 => self.text("열기 2단계", "Hot air 2"),
            FieldKind::HotAir3 => self.text("열기 3단계", "Hot air 3"),
            FieldKind::HotAir4 => self.text("열기 4단계", "Hot air 4"),
            FieldKind::HotAirSauna => self.text("사우나 열기", "Sauna air"),
            FieldKind::MigoAtmosphere => self.text("악취 나는 공기", "Foul air"),
            FieldKind::InsecticidalGas => self.text("살충 가스", "Insecticidal gas"),
            FieldKind::SmokeVent => self.text("연기 분출구", "Smoke vent"),
            FieldKind::FogKraken => self.text("수상한 안개", "Mysterious haze"),
            FieldKind::SaltWater => self.text("소금물 웅덩이", "Salt water"),
            FieldKind::Tea => self.text("쏟은 차", "Spilled tea"),
            FieldKind::Soda => self.text("쏟은 탄산음료", "Spilled soda"),
            FieldKind::Syrup => self.text("쏟은 시럽", "Spilled syrup"),
            FieldKind::Glue => self.text("쏟은 접착제", "Spilled glue"),
            FieldKind::Mutagen => self.text("쏟은 돌연변이원", "Spilled mutagen"),
            FieldKind::Alcohol => self.text("약한 술 웅덩이", "Weak alcohol"),
            FieldKind::AlcoholStrong => self.text("독한 술 웅덩이", "Strong alcohol"),
            FieldKind::PlutoniumSlurry => self.text("핵폐기물 웅덩이", "Nuclear waste"),
            FieldKind::Juice => self.text("쏟은 주스", "Spilled juice"),
            FieldKind::Oil => self.text("기름 웅덩이", "Oil"),
            FieldKind::CookingOil => self.text("식용유 웅덩이", "Cooking oil"),
            FieldKind::IndustrialLubricant => self.text("공업용 윤활유", "Lubricant"),
            FieldKind::Chemical => self.text("화학 약품 웅덩이", "Chemicals"),
            FieldKind::Condiment => self.text("쏟은 양념", "Spilled condiment"),
            FieldKind::Sewage => self.text("하수 웅덩이", "Sewage"),
            FieldKind::SoapyWater => self.text("비눗물 웅덩이", "Soapy water"),
            FieldKind::Fuel => self.text("연료 웅덩이", "Fuel"),
            FieldKind::StickyFuel => self.text("끈끈한 연료", "Sticky fuel"),
            FieldKind::GasRemover => self.text("이온화장", "Ionizing field"),
            FieldKind::VeilDarkness => self.text("어둠의 장막", "Shroud of darkness"),
            FieldKind::VeilLight => self.text("기이한 빛", "Strange light"),
            FieldKind::ArchonRift => self.text("일렁이는 그림자", "Wavering shadows"),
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
        FieldKind::PhysicalStatic | FieldKind::Dazzling => (AMBER, '#'),
        FieldKind::Blood => (RUST, '%'),
        FieldKind::GibsFlesh | FieldKind::Condiment => (RUST, '~'),
        FieldKind::GibsVeggy | FieldKind::GibsInsect | FieldKind::Mutagen | FieldKind::Sewage => {
            (MINT, '~')
        }
        FieldKind::Slime | FieldKind::GasVent | FieldKind::BloodVeggy | FieldKind::BloodInsect => {
            (MINT, '%')
        }
        FieldKind::AcidWater => (MINT, '5'),
        FieldKind::Sap => (AMBER, '5'),
        FieldKind::Sludge => (DIM, '5'),
        FieldKind::Foamcrete
        | FieldKind::GibsInvertebrate
        | FieldKind::FogKraken
        | FieldKind::Soda
        | FieldKind::Glue
        | FieldKind::Alcohol
        | FieldKind::Chemical => (PALE, '~'),
        FieldKind::TearGas | FieldKind::Bees => (AMBER, '8'),
        FieldKind::TindalosRift | FieldKind::Fatigue => (DANGER, '*'),
        FieldKind::FireVent => (DANGER, '%'),
        FieldKind::Shadow => (DIM, '%'),
        FieldKind::FlameBurst => (DANGER, '5'),
        FieldKind::PollenTriffid | FieldKind::RelaxGas | FieldKind::SwampGas => (MINT, '8'),
        FieldKind::PushItems => (DIM, '&'),
        FieldKind::ShockVent
        | FieldKind::Spotlight
        | FieldKind::HotAir1
        | FieldKind::HotAir2
        | FieldKind::HotAir3
        | FieldKind::HotAir4
        | FieldKind::HotAirSauna => (AMBER, '&'),
        FieldKind::AcidVent => (MINT, '&'),
        FieldKind::Plasma => (DANGER, '9'),
        FieldKind::Laser => (WATER, '9'),
        FieldKind::BloodInvertebrate | FieldKind::SmokeVent => (PALE, '%'),
        FieldKind::Cigsmoke
        | FieldKind::Weedsmoke
        | FieldKind::Bluntsmoke
        | FieldKind::Cracksmoke
        | FieldKind::Methsmoke => (PALE, '≋'),
        FieldKind::TindalosGas => (WATER, '≋'),
        FieldKind::Incendiary => (DANGER, '8'),
        FieldKind::ColdAir1 | FieldKind::ColdAir3 | FieldKind::ColdAir4 => (WATER, '&'),
        FieldKind::MigoAtmosphere | FieldKind::InsecticidalGas => (PALE, '8'),
        FieldKind::SaltWater | FieldKind::SoapyWater => (WATER, '~'),
        FieldKind::Tea
        | FieldKind::Syrup
        | FieldKind::AlcoholStrong
        | FieldKind::Juice
        | FieldKind::CookingOil
        | FieldKind::Fuel
        | FieldKind::StickyFuel => (AMBER, '~'),
        FieldKind::PlutoniumSlurry => (DANGER, '~'),
        FieldKind::Oil | FieldKind::IndustrialLubricant => (DIM, '~'),
        FieldKind::GasRemover => (WATER, '#'),
        FieldKind::VeilDarkness => (DIM, '*'),
        FieldKind::VeilLight => (PALE, '*'),
        FieldKind::ArchonRift => (DANGER, '≋'),
    }
}

/// The picture of a field for a client with tiles. `glyph` stands in when
/// the tileset has neither `id` nor `fallback`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    pub id: &'static str,
    pub fallback: Option<&'static str>,
    pub glyph: char,
    pub tone: Tone,
    /// BN `display_items: false`: the items of the square do not show.
    pub covers: bool,
}

/// The fields of BN `field_type.json` with `display_items: false`.
const COVERS: &[&str] = &[
    "fd_acid_vent",
    "fd_bees",
    "fd_dazzling",
    "fd_electricity",
    "fd_fatigue",
    "fd_fire",
    "fd_fire_vent",
    "fd_flame_burst",
    "fd_fog",
    "fd_fungal_haze",
    "fd_fungicidal_gas",
    "fd_gas_vent",
    "fd_incendiary",
    "fd_insecticidal_gas",
    "fd_laser",
    "fd_nuke_gas",
    "fd_plasma",
    "fd_pollen_triffid",
    "fd_push_items",
    "fd_relax_gas",
    "fd_shock_vent",
    "fd_smoke",
    "fd_smoke_vent",
    "fd_swamp_gas",
    "fd_tear_gas",
    "fd_tindalos_rift",
    "fd_toxic_gas",
    "fd_web",
];

pub(crate) fn field_look(kind: FieldKind) -> Look {
    let (color, glyph) = symbol(kind);
    let tone = match color {
        DANGER => Tone::Danger,
        AMBER => Tone::Warn,
        MINT | WATER => Tone::Good,
        RUST | DIM => Tone::Muted,
        _ => Tone::Plain,
    };
    // The first picture that BN's `looks_like` finds in the usual tilesets.
    let fallback = match kind {
        FieldKind::VeilDarkness | FieldKind::ArchonRift => Some("fd_smoke"),
        FieldKind::VeilLight => Some("fd_dazzling"),
        FieldKind::FungicidalGas => Some("fd_tear_gas"),
        FieldKind::PhysicalStatic => Some("fd_dazzling"),
        FieldKind::GibsFlesh
        | FieldKind::BloodVeggy
        | FieldKind::BloodInsect
        | FieldKind::BloodInvertebrate
        | FieldKind::Oil
        | FieldKind::IndustrialLubricant
        | FieldKind::Fuel
        | FieldKind::StickyFuel => Some("fd_blood"),
        FieldKind::GibsVeggy | FieldKind::Slime | FieldKind::Sap => Some("fd_blood_veggy"),
        FieldKind::AcidWater
        | FieldKind::AcidVent
        | FieldKind::SaltWater
        | FieldKind::Tea
        | FieldKind::Soda
        | FieldKind::Syrup
        | FieldKind::Glue
        | FieldKind::Mutagen
        | FieldKind::Alcohol
        | FieldKind::AlcoholStrong
        | FieldKind::PlutoniumSlurry
        | FieldKind::Juice
        | FieldKind::CookingOil
        | FieldKind::Chemical
        | FieldKind::Sewage
        | FieldKind::SoapyWater => Some("fd_acid"),
        FieldKind::Sludge => Some("fd_sap"),
        FieldKind::Foamcrete => Some("t_wall_resin"),
        FieldKind::TearGas
        | FieldKind::TindalosRift
        | FieldKind::Fatigue
        | FieldKind::Cigsmoke
        | FieldKind::Methsmoke
        | FieldKind::TindalosGas
        | FieldKind::SmokeVent => Some("fd_smoke"),
        FieldKind::GasVent => Some("fd_toxic_gas"),
        FieldKind::FireVent | FieldKind::FlameBurst | FieldKind::Plasma => Some("fd_fire"),
        FieldKind::PollenTriffid | FieldKind::SwampGas => Some("fd_nuke_gas"),
        FieldKind::ShockVent => Some("fd_electricity"),
        FieldKind::Laser => Some("fd_plasma"),
        FieldKind::Spotlight | FieldKind::Dazzling | FieldKind::Incendiary => Some("fd_laser"),
        FieldKind::GibsInsect => Some("fd_blood_insect"),
        FieldKind::GibsInvertebrate => Some("fd_blood_invertebrate"),
        FieldKind::Weedsmoke | FieldKind::Bluntsmoke | FieldKind::Cracksmoke => Some("fd_cigsmoke"),
        FieldKind::RelaxGas | FieldKind::InsecticidalGas => Some("fd_tear_gas"),
        FieldKind::FogKraken => Some("fd_fog"),
        FieldKind::Condiment => Some("fd_bile"),
        _ => None,
    };
    Look {
        id: kind.id(),
        fallback,
        glyph,
        tone,
        covers: COVERS.contains(&kind.id()),
    }
}

/// The fields of one square after `head`, on at most `limit` rows and at least
/// one. A row ends between two names. If some do not fit, the last row says
/// how many.
pub(super) fn field_rows(head: &str, fields: &[String], width: usize, limit: usize) -> Vec<String> {
    let mut rows = vec![head.to_owned()];
    let mut gap = "";
    for (i, field) in fields.iter().enumerate() {
        let last = rows.len() >= limit;
        let left = fields.len() - i;
        // Only the last row keeps room for the number of missing names.
        let more = if last && left > 1 {
            format!("  +{}", left - 1).len()
        } else {
            0
        };
        let row = rows.last_mut().expect("first row");
        if gap.is_empty() || row.width() + gap.len() + field.width() + more <= width {
            *row += &format!("{gap}{field}");
        } else if last {
            *row += &format!("  +{left}");
            break;
        } else {
            rows.push(format!("{}{field}", " ".repeat(head.width())));
        }
        gap = "  ";
    }
    rows
}

/// A stain leaves everything else on its tile visible, as in BN.
fn bare_floor(world: &World, p: Point) -> bool {
    world
        .map()
        .at(p)
        .is_some_and(|cell| cell.terrain.symbol == '.' && cell.furniture.is_none())
        && world.items_at(p).is_empty()
        && world.known_trap(p).is_none()
        && world.npc_at(p).is_none()
        && world.vehicle_at(p).is_none()
        && world.corpses().all(|body| body.position != p)
}

impl View {
    pub(super) fn field_marker(&self, world: &World, p: Point, visible: bool) -> Option<String> {
        if !visible || p == world.player() {
            return None;
        }
        let (kind, _) = world.shown_field(p)?;
        if !world.harmful_field(p) && !bare_floor(world, p) {
            return None;
        }
        let (color, mark) = symbol(kind);
        Some(self.paint(color, mark))
    }

    /// Tell of the thunder or lightning that came during the last action, as
    /// a full line and as a short note beside another report.
    pub(super) fn storm_news(&self, session: &Session) -> Option<[String; 2]> {
        let world = &session.mission.world;
        let report = world.storm_report()?;
        let start = session.action_start();
        let during = |second: Option<u64>| {
            second.is_some_and(|second| second * u64::from(MOVES_PER_TURN) > start)
        };
        let tr = |ko, en| self.language.text(ko, en);
        let (color, line, note) = if during(report.lightning) {
            (
                AMBER,
                tr(
                    "  번개가 번쩍이며 주위를 밝힙니다!",
                    "  A flash of lightning illuminates your surroundings!",
                ),
                tr("   번개!", "   Lightning!"),
            )
        } else if during(report.thunder) {
            (
                WATER,
                tr(
                    "  멀리서 천둥소리가 들립니다.",
                    "  You hear a distant rumble of thunder.",
                ),
                tr("   천둥!", "   Thunder!"),
            )
        } else {
            return None;
        };
        Some([line, note].map(|text| self.paint(color, text)))
    }

    pub(super) fn weather_hint(&self, world: &World, room: usize) -> Option<String> {
        let weather = world.weather()?;
        let info = if let Some((kind, level)) = world
            .shown_field(world.player())
            .filter(|_| world.harmful_field(world.player()))
        {
            format!(
                "{} {} {level}",
                symbol(kind).1,
                self.language.field_name(kind)
            )
        } else if world.elevation() < 0 {
            return None;
        } else if world.shows_temperature() {
            format!(
                "{} {:.0}°C",
                self.language.weather_name(&weather.id),
                world.local_temperature_c().unwrap_or(weather.temperature_c)
            )
        } else {
            self.language.weather_name(&weather.id).into()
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

    /// `room` is the number of rows below the heading of the screen.
    pub(super) fn weather_panel(&self, game: &Mission, cols: u16, room: usize) -> Vec<String> {
        /// The row of the current square in `lines`.
        const HERE: usize = 7;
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
            .map(|(kind, n)| {
                let glyph = symbol(kind).1;
                if kind.classic() {
                    format!("{glyph} {n}")
                } else {
                    format!("{glyph} {} {n}", self.language.field_name(kind))
                }
            })
            .collect::<Vec<_>>();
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
                line(&if world.shows_temperature() {
                    format!(
                        "{}   {:.1}°C   {} {}%   {} hPa",
                        self.language.weather_name(&now.id),
                        world.local_temperature_c().unwrap_or(now.temperature_c),
                        tr("습도", "RH"),
                        now.humidity,
                        now.pressure_hpa
                    )
                } else {
                    format!(
                        "{}   {} {}%   {} hPa",
                        self.language.weather_name(&now.id),
                        tr("습도", "RH"),
                        now.humidity,
                        now.pressure_hpa
                    )
                }),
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
                "{} {:+}   {} {}   {} +{}",
                tr("광량", "Light"),
                now.light_modifier,
                tr("소리", "Sound"),
                if now.sound_attenuation == 0 {
                    "0".to_owned()
                } else {
                    format!("−{}", now.sound_attenuation)
                },
                tr("산포", "Dispersion"),
                now.ranged_penalty
            )),
            rule.clone(),
            line(&format!(
                "{} {:.2}°C   {} {}%   {} {}",
                tr("체온", "Body"),
                f32::from(body.body_temp_centi_c) / 100.,
                tr("젖음", "Wet"),
                body.wetness,
                tr("속도", "Speed"),
                if body.speed_penalty() == 0 {
                    "0".to_owned()
                } else {
                    format!("−{}", body.speed_penalty())
                }
            )),
            line(&format!(
                "{} {}   {} {}   {} {}",
                tr("방사능", "Radiation"),
                body.radiation,
                tr("연기", "Smoke"),
                body.smoke,
                tr("독", "Poison"),
                body.poison
            )),
            self.paint(
                MINT,
                line(tr("현 위치   위험 물질 없음", "Here   No active fields")),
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
                tr("약한 동상", "Frostnip")
            } else if risk.frostbite_timer > 0 {
                tr("동상 위험", "Frost risk")
            } else if parts[0].cold() > 0 {
                tr("저체온", "Hypothermia")
            } else if hottest.hot() > 0 {
                tr("과열", "Overheating")
            } else if coldest.cold() > 0 {
                tr("추위", "Cold")
            } else {
                tr("보통", "Normal")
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
                    tr("보온력", "Warmth"),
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
            let time_text = if world.shows_exact_time() {
                format!("{:02}:{:02}", time.hour, time.minute)
            } else {
                crt_core::World::approx_time_label(time, self.language.korean()).to_owned()
            };
            let temp_text = if world.shows_temperature() {
                format!("{:.1}°C", forecast.temperature_c)
            } else {
                "--°C".to_owned()
            };
            lines.push(line(&format!(
                "+{hours}h   {time_text}   {}  {temp_text}  {} km/h",
                self.language.weather_name(&forecast.id),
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
                    tr("진균체 감염", "Fungal infection"),
                    fungus.intensity,
                    fungus.seconds,
                    body.fungal_penalty
                ));
            } else if body.fungal_penalty > 0 {
                contact.push(format!(
                    "{} −{}",
                    tr("진균체 감염", "Fungal infection"),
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
            for (kind, _) in world
                .fields_at(world.player())
                .filter(|(kind, _)| kind.classic())
            {
                let level = world.field_exposure(kind);
                let name = self.language.field_name(kind);
                if level == 0 {
                    contact.push(format!("{name} {}", tr("차단", "blocked")));
                } else {
                    contact.push(format!("{name} {level}"));
                }
            }
        }
        // The key line and the row for the contact follow. A square with many
        // fields may take the row of the legend, which has none of the new kinds.
        let free = room.saturating_sub(lines.len() + 1);
        let head = format!("{}   ", tr("현 위치", "Here"));
        let here = |limit| field_rows(&head, &fields, width, limit);
        let legend = contact.is_empty() && here(free + 1).len() <= free;
        if !fields.is_empty() {
            let limit = if contact.is_empty() { free + 1 } else { free };
            let rows = here(limit).into_iter();
            let rows = rows.map(|row| self.paint(DANGER, line(&row)));
            lines.splice(HERE..=HERE, rows);
        }
        if legend {
            lines.push(line(tr(
                "▲ 화염   ≋ 연기   ☠ 독가스   ☢ 방사성 가스",
                "▲ Fire   ≋ Smoke   ☠ Toxic gas   ☢ Nuclear gas",
            )));
        } else if !contact.is_empty() {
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
