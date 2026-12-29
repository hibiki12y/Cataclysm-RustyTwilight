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
        StrUp => ("근력 +4", "Strength +4"),
        DexUp => ("민첩성 +4", "Dexterity +4"),
        PerUp => ("지각력 +4", "Perception +4"),
        IntUp => ("지능 +4", "Intelligence +4"),
        AllUp => ("모든 능력치 +2", "All stats +2"),
        SpeedUp => ("속도 +20", "Speed +20"),
        Pblue => ("방사능 감소", "Reduces radiation"),
        Snakes => (
            "피격당하면 우호적인 뱀 소환",
            "Summons friendly snakes when you're hit",
        ),
        Invisible => ("투명화", "Makes you invisible"),
        Clairvoyance => ("엑스레이 시야", "See through walls"),
        ClairvoyancePlus => ("향상된 엑스레이 시야", "See through walls farther"),
        SuperClairvoyance => ("상위 엑스레이 시야", "See through walls at great distance"),
        Stealth => ("발걸음 소음 감소", "Your steps are quieted"),
        Extinguish => ("인근 불 소화", "May extinguish nearby flames"),
        Glow => ("발광", "Emits light"),
        Psyshield => (
            "공포 및 마비로부터 보호",
            "Protects from fear and paralysis",
        ),
        ResistElectricity => ("전격으로부터 보호", "Protection from electricity"),
        CarryMore => ("운반용량 증가", "Increases carrying capacity"),
        SapLife => (
            "좀비가 아닌 괴물 처치시 치유",
            "Killing non-zombie monsters may heal you",
        ),
        Fun => ("상시 기분 상승", "Passive morale boost"),
        Hunger => ("허기 증가", "Increases hunger"),
        Thirst => ("갈증 증가", "Increases thirst"),
        Smoke => ("주기적 연기 배출", "Emits smoke occasionally"),
        Evil => ("사악한 존재감 부여", "Adds an evil presence"),
        Schizo => ("조현병 효과", "Mimics schizophrenia"),
        Radioactive => ("방사능 증가", "Increases your radiation"),
        Mutagenic => ("느린 변이 발생", "Mutates you slowly"),
        Attention => ("이계의 관심 유발", "Draws netherworld attention"),
        StrDown => ("근력 -3", "Strength -3"),
        DexDown => ("민첩성 -3", "Dexterity -3"),
        PerDown => ("지각력 -3", "Perception -3"),
        IntDown => ("지능 -3", "Intelligence -3"),
        AllDown => ("모든 능력치 -2", "All stats -2"),
        SpeedDown => ("속도 -20", "Speed -20"),
        ForceTeleport => ("주기적 강제 공간이동", "Occasionally forces a teleport"),
        MovementNoise => ("이동시 소음 유발", "Makes noise when you move"),
        BadWeather => (
            "악천후 가능성 상승",
            "More likely to experience bad weather",
        ),
        Sick => ("지속적 건강 악화", "Decreases health over time"),
    }
}

fn active(effect: ArtifactActive) -> (&'static str, &'static str) {
    use ArtifactActive::*;
    match effect {
        Null | Split => ("효과 없음", "No effect"),
        Storm => ("전기장 유발", "Emits shock fields"),
        Fireball => ("화염구 발사", "Launches fireballs"),
        Adrenaline => ("아드레날린 분비", "Adrenaline rush"),
        Map => ("인근 지역 드러냄", "Reveals the area around you"),
        Blood => ("사방에 피를 흩뿌림", "Shoots blood all over"),
        Fatigue => ("초차원적 피로 유발", "Creates interdimensional fatigue"),
        Acidball => ("강산 분출", "Launches acid"),
        Pulse => ("인근 지형 파괴", "Destroys adjacent terrain"),
        Heal => ("가벼운 상처 치료", "Heals minor damage"),
        Confused => ("근처 괴물을 혼란에 빠뜨림", "Confuses nearby monsters"),
        Entrance => (
            "근처 괴물을 우호적으로 만듬",
            "May make nearby monsters friendly",
        ),
        Bugs => ("우호적 곤충 소환", "May summon friendly insects"),
        Teleport => ("자신을 공간이동시킴", "Teleports you"),
        Light => ("일시적 광원", "Temporary light source"),
        Growth => ("신속한 식물 성장", "Rapid plant growth"),
        Hurtall => ("모든 괴물에게 피해입힘", "Hurts all monsters"),
        Fun => ("일시적 기분 상승", "Temporary morale bonus"),
        Radiation => ("방사성 가스 분출", "Spews radioactive gas"),
        Pain => ("고통 증가", "Increases pain"),
        Mutate => ("돌연변이 가능성 발생", "Chance of mutation"),
        Paralyze => ("자신을 마비시킴", "Paralyzes you"),
        Firestorm => ("주변에 불을 피움", "Spreads fire around you"),
        Attention => (
            "하위 거주민의 관심을 유발함",
            "Draws attention from sub-prime denizens",
        ),
        Teleglow => ("텔레포트 후유증을 유발함", "Causes teleglow"),
        Noise => ("커다란 소음", "Loud noise"),
        Scream => ("소음 및 기분 악화", "Noise and morale penalty"),
        Dim => ("하늘을 어둡게 만듬", "Darkens the sky"),
        Flash => ("섬광탄", "Flashbang"),
        Vomit => ("사용자가 구토함", "User vomits"),
        Shadows => ("그림자 개체를 소환함", "Summons shadow creatures"),
        StaminaEmpty => ("지구력 대부분을 비워버림", "Empties most of your stamina"),
    }
}

fn charge(kind: ChargeType) -> (&'static str, &'static str) {
    match kind {
        ChargeType::Null => ("충전량 없음", "No charges"),
        ChargeType::Time => ("시간 경과에 따라 재충전됨", "Recharges over time"),
        ChargeType::Solar => ("햇빛을 받아 재충전됨", "Recharges in sunlight"),
        ChargeType::Pain => ("고통에 의해 재충전됨", "Recharges from pain"),
        ChargeType::Hp => ("건강을 악화시키고 재충전됨", "Recharges from health loss"),
        ChargeType::Fatigue => ("피로를 유발하고 재충전됨", "Recharges from fatigue"),
        ChargeType::Portal => ("포탈 인근에서 재충전됨", "Recharges near portals"),
    }
}

fn requirement(req: ChargeReq) -> (&'static str, &'static str) {
    match req {
        ChargeReq::Null => ("필요한 요구사항 없음", "No special requirement"),
        ChargeReq::Equip => ("반드시 장비되어야 함", "Must be equipped"),
        ChargeReq::Skin => (
            "반드시 맨몸에 착용되어야 함",
            "Must be worn against bare skin",
        ),
        ChargeReq::Sleep => ("수면 중에 재충전됨", "Charges while sleeping"),
        ChargeReq::Rad => ("방사능을 통해 재충전됨", "Charges in radiation"),
        ChargeReq::Wet => ("젖어있을 때 재충전됨", "Charges while wet"),
        ChargeReq::Sky => ("맑은 하늘 아래에서 재충전됨", "Charges under open sky"),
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
                "충전 요구사항",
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
            "활성화됨",
            "Activated",
            art.activated.iter().map(|&e| active(e)).collect(),
        );
        for (ko, en, list) in [
            ("손에 들고 있음", "Wielded", &art.wielded),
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
                "분석할 아티팩트가 없습니다.",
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
