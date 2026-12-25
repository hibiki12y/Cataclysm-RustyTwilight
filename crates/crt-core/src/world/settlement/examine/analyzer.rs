//! `ARTIFACT_ANALYZER`: the report of `data/json/lua/iuse/artifact_analyzer.lua`
//! about one carried artifact. It costs nothing and changes nothing.
use super::tools::{on_foot, square};
use crate::{
    catalog::{ArtifactActive, ArtifactPassive, ChargeReq, ChargeType},
    gates,
    work::{Choice, Finish, Job, Plan, Target, Words, Worker},
    Item, Point, World,
};
use anyhow::bail;

const ACTION: &str = "ARTIFACT_ANALYZER";
pub(in crate::world) const ID: &str = "artifact_analyzer";

fn passive(effect: ArtifactPassive) -> (&'static str, &'static str) {
    use ArtifactPassive::*;
    match effect {
        Null | Split => ("효과 없음", "No effect"),
        StrUp => ("힘 +4", "Strength +4"),
        DexUp => ("민첩 +4", "Dexterity +4"),
        PerUp => ("지각 +4", "Perception +4"),
        IntUp => ("지능 +4", "Intelligence +4"),
        AllUp => ("모든 능력치 +2", "All stats +2"),
        SpeedUp => ("속도 +20", "Speed +20"),
        Pblue => ("방사선 감소", "Reduces radiation"),
        Snakes => (
            "맞으면 우호적인 뱀 소환",
            "Summons friendly snakes when you're hit",
        ),
        Invisible => ("모습을 감춤", "Makes you invisible"),
        Clairvoyance => ("벽 너머를 봄", "See through walls"),
        ClairvoyancePlus => ("벽 너머를 더 멀리 봄", "See through walls farther"),
        SuperClairvoyance => (
            "벽 너머를 아주 멀리 봄",
            "See through walls at great distance",
        ),
        Stealth => ("발소리가 줄어듦", "Your steps are quieted"),
        Extinguish => ("주변 불길을 끄기도 함", "May extinguish nearby flames"),
        Glow => ("빛을 냄", "Emits light"),
        Psyshield => ("공포와 마비를 막음", "Protects from fear and paralysis"),
        ResistElectricity => ("전기 보호", "Protection from electricity"),
        CarryMore => ("운반 한도 증가", "Increases carrying capacity"),
        SapLife => (
            "좀비가 아닌 적을 죽이면 회복하기도 함",
            "Killing non-zombie monsters may heal you",
        ),
        Fun => ("기분이 나아짐", "Passive morale boost"),
        Hunger => ("허기 증가", "Increases hunger"),
        Thirst => ("갈증 증가", "Increases thirst"),
        Smoke => ("가끔 연기를 냄", "Emits smoke occasionally"),
        Evil => ("사악한 기운", "Adds an evil presence"),
        Schizo => ("조현병을 흉내 냄", "Mimics schizophrenia"),
        Radioactive => ("방사선 축적", "Increases your radiation"),
        Mutagenic => ("서서히 돌연변이", "Mutates you slowly"),
        Attention => ("저세상의 주의를 끔", "Draws netherworld attention"),
        StrDown => ("힘 -3", "Strength -3"),
        DexDown => ("민첩 -3", "Dexterity -3"),
        PerDown => ("지각 -3", "Perception -3"),
        IntDown => ("지능 -3", "Intelligence -3"),
        AllDown => ("모든 능력치 -2", "All stats -2"),
        SpeedDown => ("속도 -20", "Speed -20"),
        ForceTeleport => ("가끔 강제 순간이동", "Occasionally forces a teleport"),
        MovementNoise => ("움직일 때 소리가 남", "Makes noise when you move"),
        BadWeather => (
            "궂은 날씨가 잦아짐",
            "More likely to experience bad weather",
        ),
        Sick => ("건강이 나빠짐", "Decreases health over time"),
    }
}

fn active(effect: ArtifactActive) -> (&'static str, &'static str) {
    use ArtifactActive::*;
    match effect {
        Null | Split => ("효과 없음", "No effect"),
        Storm => ("전기장 방출", "Emits shock fields"),
        Fireball => ("화염구 발사", "Launches fireballs"),
        Adrenaline => ("아드레날린 분출", "Adrenaline rush"),
        Map => ("주변 지역 파악", "Reveals the area around you"),
        Blood => ("사방에 피를 뿌림", "Shoots blood all over"),
        Fatigue => ("차원 피로 생성", "Creates interdimensional fatigue"),
        Acidball => ("산성 발사", "Launches acid"),
        Pulse => ("주변 지형 파괴", "Destroys adjacent terrain"),
        Heal => ("가벼운 상처 치유", "Heals minor damage"),
        Confused => ("주변 괴물 혼란", "Confuses nearby monsters"),
        Entrance => (
            "주변 괴물이 우호적이 되기도 함",
            "May make nearby monsters friendly",
        ),
        Bugs => ("우호적인 벌레를 부르기도 함", "May summon friendly insects"),
        Teleport => ("순간이동", "Teleports you"),
        Light => ("일시적인 광원", "Temporary light source"),
        Growth => ("식물 급성장", "Rapid plant growth"),
        Hurtall => ("모든 괴물에게 피해", "Hurts all monsters"),
        Fun => ("일시적인 기분 상승", "Temporary morale bonus"),
        Radiation => ("방사성 기체 분출", "Spews radioactive gas"),
        Pain => ("통증 증가", "Increases pain"),
        Mutate => ("돌연변이 가능성", "Chance of mutation"),
        Paralyze => ("마비", "Paralyzes you"),
        Firestorm => ("주위에 불을 퍼뜨림", "Spreads fire around you"),
        Attention => (
            "저차원 존재의 주의를 끔",
            "Draws attention from sub-prime denizens",
        ),
        Teleglow => ("텔레글로우 유발", "Causes teleglow"),
        Noise => ("큰 소음", "Loud noise"),
        Scream => ("소음과 사기 저하", "Noise and morale penalty"),
        Dim => ("하늘이 어두워짐", "Darkens the sky"),
        Flash => ("섬광", "Flashbang"),
        Vomit => ("구토", "User vomits"),
        Shadows => ("그림자 생물 소환", "Summons shadow creatures"),
        StaminaEmpty => ("기력 대부분 소진", "Empties most of your stamina"),
    }
}

fn charge(kind: ChargeType) -> (&'static str, &'static str) {
    match kind {
        ChargeType::Null => ("충전 없음", "No charges"),
        ChargeType::Time => ("시간이 지나면 충전", "Recharges over time"),
        ChargeType::Solar => ("햇빛으로 충전", "Recharges in sunlight"),
        ChargeType::Pain => ("통증으로 충전", "Recharges from pain"),
        ChargeType::Hp => ("체력 손실로 충전", "Recharges from health loss"),
        ChargeType::Fatigue => ("피로로 충전", "Recharges from fatigue"),
        ChargeType::Portal => ("차원문 근처에서 충전", "Recharges near portals"),
    }
}

fn requirement(req: ChargeReq) -> (&'static str, &'static str) {
    match req {
        ChargeReq::Null => ("특별한 조건 없음", "No special requirement"),
        ChargeReq::Equip => ("장비해야 함", "Must be equipped"),
        ChargeReq::Skin => ("맨살에 닿아야 함", "Must be worn against bare skin"),
        ChargeReq::Sleep => ("자는 동안 충전", "Charges while sleeping"),
        ChargeReq::Rad => ("방사선 속에서 충전", "Charges in radiation"),
        ChargeReq::Wet => ("젖어 있을 때 충전", "Charges while wet"),
        ChargeReq::Sky => ("지상 위 높은 곳에서 충전", "Charges under open sky"),
    }
}

impl World<'_> {
    /// The carried artifacts in the order of their ids.
    fn carried_artifacts(&self) -> Vec<(u64, Item)> {
        if !self.in_wave(gates::ITEMS_RELIC_ACTIVE) {
            return Vec::new();
        }
        let data = self.map.catalog();
        self.instances()
            .filter(|it| it.position.is_none() && data.artifact(it.kind).is_some())
            .map(|it| (it.id, it.kind))
            .collect()
    }

    fn artifact_name(&self, kind: Item) -> String {
        self.item_definition(kind)
            .map_or_else(|| self.item_id(kind).to_owned(), |d| d.name.clone())
    }

    /// The analysis of one carried artifact, line by line.
    pub fn artifact_report(&self, id: u64) -> Option<Vec<Words>> {
        let kind = self.carried_artifacts().into_iter().find(|a| a.0 == id)?.1;
        let art = self.map.catalog().artifact(kind)?;
        let name = self.artifact_name(kind);
        let pair = |ko: &str, en: &str, value: (&str, &str)| {
            Words::new(format!("{ko}: {}", value.0), format!("{en}: {}", value.1))
        };
        let mut lines = vec![
            Words::new("유물 분석 단말기", "ARTIFACT ANALYSIS TERMINAL"),
            pair("대상", "SUBJECT", (&name, &name)),
            Words::new("분석 결과", "SCAN RESULTS"),
            pair("충전", "Charge", charge(art.charge_type)),
            pair(
                "충전 조건",
                "Charge Requirement",
                requirement(art.charge_req),
            ),
        ];
        let mut section = |ko: &str, en: &str, entries: Vec<(&str, &str)>| {
            if entries.is_empty() {
                lines.push(pair(ko, en, ("없음", "None")));
                return;
            }
            lines.push(Words::new(format!("{ko}:"), format!("{en}:")));
            lines.extend(
                entries
                    .iter()
                    .map(|(ko, en)| Words::new(format!("- {ko}"), format!("- {en}"))),
            );
        };
        section(
            "발동",
            "Activated",
            art.activated.iter().map(|&e| active(e)).collect(),
        );
        for (ko, en, list) in [
            ("손에 듦", "Wielded", &art.wielded),
            ("착용", "Worn", &art.worn),
            ("소지", "Carried", &art.carried),
        ] {
            section(ko, en, list.iter().map(|&e| passive(e)).collect());
        }
        Some(lines)
    }

    fn analyzer_at(&self, at: Point) -> bool {
        self.in_wave(gates::ITEMS_RELIC_ACTIVE) && !self.furniture_tools_for(at, ACTION).is_empty()
    }
}

fn selected(world: &World<'_>, at: Point, pick: &str) -> Result<Vec<Words>, Words> {
    on_foot(world)?;
    if !world.analyzer_at(at) {
        return Err(super::tools::gone());
    }
    pick.parse()
        .ok()
        .and_then(|id| world.artifact_report(id))
        .ok_or_else(|| {
            Words::new(
                "분석할 유물이 없습니다.",
                "You have no artifacts to analyze.",
            )
        })
}

pub(super) const ANALYZE: Job = Job {
    id: ID,
    wave: gates::ITEMS_RELIC_ACTIVE,
    name: ("유물 분석", "Analyze an artifact"),
    choices: |world, worker, target| {
        let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
            return Vec::new();
        };
        if !world.analyzer_at(at) {
            return Vec::new();
        }
        let carried = world.carried_artifacts();
        if carried.is_empty() {
            // The refusal says why.
            return vec![Choice::default()];
        }
        carried
            .into_iter()
            .map(|(id, kind)| {
                let name = world.artifact_name(kind);
                Choice {
                    pick: id.to_string(),
                    label: Some(Words::new(name.clone(), name)),
                    ..Choice::default()
                }
            })
            .collect()
    },
    plan: |world, order| {
        let at = square(order).map_err(|_| super::tools::gone())?;
        selected(world, at, &order.pick)?;
        Ok(Plan {
            moves: 0,
            note: None,
        })
    },
    check: |_, _| bail!("an analysis is done at once"),
    finish: |world, work| {
        let at = square(&work.order)?;
        let said = selected(world, at, &work.order.pick).unwrap_or_else(|words| vec![words]);
        Ok(Finish { said, next: None })
    },
    ..Job::PLAIN
};
