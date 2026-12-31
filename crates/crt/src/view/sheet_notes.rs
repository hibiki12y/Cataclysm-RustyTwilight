//! What BN writes under the boxes of its character screen: the use of a stat
//! or the cost of the burden on a body part (`src/character_display.cpp`).
use super::snapshot::StatBlock;
use super::Language;
use crt_core::{BodySite, ThermalPart, World};
use serde::Serialize;

/// A sentence and the figures below it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Note {
    #[serde(skip_serializing_if = "str::is_empty")]
    pub lead: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<(&'static str, String)>,
}

/// A body part, or both halves of a pair that carry the same burden and have
/// the same temperature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Site {
    pub site: BodySite,
    pub pair: bool,
    pub burden: u32,
    /// The part of `burden` that comes from garments on the same layer.
    pub layers: u32,
    /// BN's scale: 0 is comfortable, and -100 and 100 are deadly.
    /// The eyes have no temperature of their own.
    pub warmth: Option<i16>,
}

fn thermal(site: BodySite) -> Option<ThermalPart> {
    Some(match site {
        BodySite::Eyes => return None,
        BodySite::Torso => ThermalPart::Torso,
        BodySite::Head => ThermalPart::Head,
        BodySite::Mouth => ThermalPart::Mouth,
        BodySite::ArmL => ThermalPart::ArmL,
        BodySite::ArmR => ThermalPart::ArmR,
        BodySite::HandL => ThermalPart::HandL,
        BodySite::HandR => ThermalPart::HandR,
        BodySite::LegL => ThermalPart::LegL,
        BodySite::LegR => ThermalPart::LegR,
        BodySite::FootL => ThermalPart::FootL,
        BodySite::FootR => ThermalPart::FootR,
    })
}

/// The rows of ENCUMBRANCE AND WARMTH, in BN's order.
pub(crate) fn sites(world: &World<'_>) -> Vec<Site> {
    use BodySite::{ArmL, ArmR, Eyes, FootL, FootR, HandL, HandR, Head, LegL, LegR, Mouth, Torso};
    let parts = world.exposure().and_then(|e| e.parts.as_ref());
    let targets = world.target_temperatures();
    let one = |site: BodySite| Site {
        site,
        pair: false,
        burden: world.site_encumbrance(site),
        layers: world.layer_penalty(site),
        warmth: parts.zip(thermal(site)).and_then(|(parts, part)| {
            let idx = parts.iter().position(|entry| entry.part == part)?;
            let temp = targets.map_or(parts[idx].centi_c, |t| t[idx]);
            Some((temp - 3700) / 10)
        }),
    };
    let mut rows = vec![one(Head), one(Eyes), one(Mouth), one(Torso)];
    for (left, right) in [(ArmL, ArmR), (HandL, HandR), (LegL, LegR), (FootL, FootR)] {
        let (left, right) = (one(left), one(right));
        if (left.burden, left.layers, left.warmth) == (right.burden, right.layers, right.warmth) {
            rows.push(Site { pair: true, ..left });
        } else {
            rows.extend([left, right]);
        }
    }
    rows
}

pub(crate) fn site_name(language: Language, row: Site) -> &'static str {
    let (ko, en) = match (row.site, row.pair) {
        (BodySite::Head, _) => ("머리", "Head"),
        (BodySite::Eyes, _) => ("눈", "Eyes"),
        (BodySite::Mouth, _) => ("입", "Mouth"),
        (BodySite::Torso, _) => ("상체", "Torso"),
        (BodySite::ArmL | BodySite::ArmR, true) => ("양팔", "Arms"),
        (BodySite::ArmL, false) => ("왼팔", "L. Arm"),
        (BodySite::ArmR, false) => ("오른팔", "R. Arm"),
        (BodySite::HandL | BodySite::HandR, true) => ("손", "Hands"),
        (BodySite::HandL, false) => ("왼손", "L. Hand"),
        (BodySite::HandR, false) => ("오른손", "R. Hand"),
        (BodySite::LegL | BodySite::LegR, true) => ("다리", "Legs"),
        (BodySite::LegL, false) => ("왼다리", "L. Leg"),
        (BodySite::LegR, false) => ("오른다리", "R. Leg"),
        (BodySite::FootL | BodySite::FootR, true) => ("발", "Feet"),
        (BodySite::FootL, false) => ("왼발", "L. Foot"),
        (BodySite::FootR, false) => ("오른발", "R. Foot"),
    };
    language.text(ko, en)
}

/// `get_encumbrance_description`.
pub(crate) fn burden(language: Language, row: Site, athletics: u8) -> Note {
    let t = |ko, en| language.text(ko, en);
    let load = i64::from(row.burden) * if row.pair { 2 } else { 1 };
    let real = load as f64;
    let swimming = |moves: f64| {
        (
            t("수영 이동 비용", "Swimming movement point cost"),
            format!("{:+}", moves as i64),
        )
    };
    let dodge = |change: f64| (t("회피 기술", "Dodge skill"), format!("{change:+.1}"));
    let running = |rate: f64| {
        (
            t("이동 비용", "Movement point cost"),
            format!("{:+}", (real * rate) as i64),
        )
    };
    let melee = |moves: i64| {
        (
            t(
                "근접 및 투척 공격 비용",
                "Melee and thrown attack movement point cost",
            ),
            format!("{moves:+}"),
        )
    };
    let athletics = f64::from(athletics);
    let (lead, rows) = match row.site {
        BodySite::Torso => (
            "",
            vec![
                (
                    t("근접 공격 판정", "Melee attack rolls"),
                    format!("{:+}%", (-load).max(-80)),
                ),
                dodge(-real / 10.),
                swimming(real / 10. * (80. - athletics * 3.)),
                melee(load),
            ],
        ),
        BodySite::Head => (
            t(
                "머리의 방해도는 아무 영향이 없고, 착용할 수 있는 양만 제한합니다.",
                "Head encumbrance has no effect; it simply limits how much you can put on.",
            ),
            vec![],
        ),
        BodySite::Eyes => (
            "",
            vec![
                (
                    t(
                        "함정 확인과 원거리 사격의 지각",
                        "Perception when checking traps or firing ranged weapons",
                    ),
                    format!("{:+}", -(load / 10)),
                ),
                (
                    t("투척 분산도", "Dispersion when throwing items"),
                    format!("{:+}", load * 10),
                ),
                (
                    t("야간 시야 거리", "Night vision range"),
                    format!("{:+.1}", -real / 10.),
                ),
            ],
        ),
        BodySite::Mouth => (
            t(
                "입을 가리면 숨쉬기와 숨 고르기가 어려워집니다.",
                "Covering your mouth will make it more difficult to breathe and catch your breath.",
            ),
            vec![(
                t("지구력 회복", "Stamina Regeneration"),
                format!("{:+}", -(load / 5)),
            )],
        ),
        BodySite::ArmL | BodySite::ArmR => (
            t(
                "팔의 방해도는 근접 공격의 지구력 소모와 원거리 무기의 명중률에 영향을 줍니다.",
                "Arm encumbrance affects stamina cost of melee attacks and accuracy with ranged weapons.",
            ),
            vec![
                (
                    t("근접 공격 지구력 소모", "Melee stamina cost"),
                    format!("{:+}", load * 2),
                ),
                (
                    t("원거리 공격 분산도", "Dispersion when using ranged attacks"),
                    format!("{:+.1}", real / 5.),
                ),
            ],
        ),
        BodySite::HandL | BodySite::HandR => (
            t(
                "물건을 다루는 속도가 느려집니다.",
                "Reduces the speed at which you can handle or manipulate items.",
            ),
            vec![
                (
                    t("재장전 비용", "Reloading movement point cost"),
                    format!("{:+}", load / 10 * 15),
                ),
                (
                    t("투척할 때의 민첩", "Dexterity when throwing items"),
                    format!("{:+.1}", -real / 10.),
                ),
                melee(load / 2),
            ],
        ),
        BodySite::LegL | BodySite::LegR => (
            "",
            vec![
                running(0.15),
                swimming((load / 10) as f64 * (50. - athletics * 2.) / 2.),
                dodge(-real / 40.),
            ],
        ),
        BodySite::FootL | BodySite::FootR => ("", vec![running(0.25)]),
    };
    // Rust writes the sign of a negative zero, and BN does not.
    let rows = rows
        .into_iter()
        .map(|(label, value)| match value.as_str() {
            "-0.0" => (label, "+0.0".to_owned()),
            _ => (label, value),
        })
        .collect();
    Note { lead, rows }
}

/// `draw_stats_info` for strength, dexterity, intelligence and perception.
pub(crate) fn stats(world: &World<'_>, language: Language, stats: &StatBlock) -> Vec<Note> {
    let t = |ko, en| language.text(ko, en);
    let torso = world
        .injuries()
        .and_then(|all| {
            all.parts()
                .find(|(part, _)| *part == crt_core::BodyPart::Torso)
        })
        .map(|(_, state)| state.max_hp);
    let missing = |stat: u8, rate: f64| ((20. - f64::from(stat)) * rate).max(0.) as i64;
    let mut strength = Vec::new();
    if let Some(hp) = torso {
        strength.push((t("기본 HP", "Base HP"), hp.to_string()));
    }
    strength.push((
        t("운반 한계 (kg)", "Carry weight (kg)"),
        format!("{:.1}", world.load().capacity_mg as f64 / 1e6),
    ));
    strength.push((
        t("근접 피해", "Melee damage"),
        format!("{:.1}", f64::from(stats.strength) * 0.75),
    ));
    let dodge = 100. / (2. + f32::from(stats.dexterity) / 4.).max(1.);
    let dexterity = vec![
        (
            t("원거리 페널티", "Ranged penalty"),
            format!("{:+}", -missing(stats.dexterity, 0.5)),
        ),
        (
            t(
                "대상의 회피 1당 투척 페널티",
                "Throwing penalty per target's dodge",
            ),
            format!("{:+}", dodge as i64),
        ),
    ];
    let intelligence = vec![
        (
            t("독서 시간", "Read times"),
            format!("{}%", world.reading_minute(0) / 60),
        ),
        (
            t("제작 보너스", "Crafting bonus"),
            format!("+{}%", stats.intelligence),
        ),
    ];
    let mut perception = vec![
        (
            t("기본 야간 시야 거리", "Base night vision range"),
            format!("{:.1}", f64::from(stats.perception) / 3. - 1.),
        ),
        (
            t("함정 감지 수준", "Trap detection level"),
            stats.perception.to_string(),
        ),
    ];
    let aim = missing(stats.perception, 1.2);
    if aim > 0 {
        perception.push((t("조준 페널티", "Aiming penalty"), format!("{:+}", -aim)));
    }
    vec![
        Note {
            lead: t(
                "근력은 근접 공격력에 영향을 끼치고, 한계 하중과 최대 HP를 결정하며, 많은 질병에 대한 저항력을 갖춰주고, 육체적인 힘이 필요한 행동의 효과에 영향을 끼칩니다.",
                "Strength affects your melee damage, the amount of weight you can carry, your total HP, your resistance to many diseases, and the effectiveness of actions which require brute force.",
            ),
            rows: strength,
        },
        Note {
            lead: t(
                "민첩성은 근접 공격 명중률에 영향을 끼치고, 안정적으로 화기를 다루는 데 도움을 주며, 정밀함을 필요로 하는 많은 행동의 성공률을 높여줍니다.",
                "Dexterity affects your chance to hit in melee combat, helps you steady your gun for ranged combat, and enhances many actions that require finesse.",
            ),
            rows: dexterity,
        },
        Note {
            lead: t(
                "지능은 대부분의 상황에서 중요성이 떨어지는 능력치이지만, 전자제품 제작처럼 복잡한 작업에는 필수적입니다. 또한, 독서로 얻을 수 있는 기술 숙련량에도 영향을 미칩니다.",
                "Intelligence is less important in most situations, but it is vital for more complex tasks like electronics crafting.  It also affects how much skill you can pick up from reading a book.",
            ),
            rows: intelligence,
        },
        Note {
            lead: t(
                "지각력은 원거리 전투에서 가장 중요한 능력치이며, 함정, 위장 중인 개체, 그리고 다른 흥미로운 것들을 발견하는데 영향을 끼칩니다.",
                "Perception is the most important stat for ranged combat.  It's also used for detecting traps, camouflaged creatures, and other things of interest.",
            ),
            rows: perception,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: the cost lines of a burdened torso and of equal hands.
    /// Why: BN doubles the burden of a pair, limits the attack penalty to 80%
    /// and cuts the fractions of moves. A player plans clothing with these.
    /// How: compare the rows with values worked out from BN's formulas.
    #[test]
    fn burden_figures_follow_bn() {
        let row = |site, pair, burden| Site {
            site,
            pair,
            burden,
            layers: 0,
            warmth: None,
        };
        let values = |note: Note| note.rows.into_iter().map(|row| row.1).collect::<Vec<_>>();
        let torso = burden(Language::En, row(BodySite::Torso, false, 90), 2);
        assert_eq!(values(torso), ["-80%", "-9.0", "+666", "+90"]);
        let hands = burden(Language::En, row(BodySite::HandL, true, 18), 0);
        assert_eq!(values(hands), ["+45", "-3.6", "+18"]);
        let legs = burden(Language::En, row(BodySite::LegL, true, 0), 0);
        assert_eq!(values(legs), ["+0", "+0", "+0.0"]);
    }
}
