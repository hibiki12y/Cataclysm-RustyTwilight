//! The score list and the text of the memorial file (BN `show_scores_ui` and
//! `memorial_logger::write`). Writing the file is in `mission::memorial`.

use std::collections::BTreeMap;

use crt_core::{gates, BodyPart, ScoreLine};

use super::{
    panels::{ListPanel, PanelRow, Passage},
    statistics::ROWS,
    victory, Language, View,
};
use crate::{
    controls::{
        panels::{Deed, PanelDef, Step},
        PanelMenu, Session,
    },
    mission::format_time,
};

/// BN shows this many messages.
const MESSAGES: usize = 20;

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "scores",
    key: None,
    label: ("점수", "Scores"),
    // Also after the end, to read what happened.
    available: |game| {
        let world = &game.mission.world;
        world.in_wave(gates::MISC_SCORES_MEMORIAL) && world.statistics().is_some()
    },
    open: |_| Step::Free,
    content: list,
    choose,
};

fn choose(_: &mut Session, _: u64, _: &Deed) -> anyhow::Result<Step> {
    anyhow::bail!("no such action in the scores")
}

/// One line for each score of the data that has a value now.
fn scores(game: &Session, language: Language) -> anyhow::Result<Vec<String>> {
    let world = &game.mission.world;
    let data = world.map().catalog();
    let Some(stats) = world.statistics() else {
        return Ok(Vec::new());
    };
    let statistics = data.statistics_catalog()?;
    let lines = data
        .scores_catalog()?
        .lines(|id| statistics.value(id, stats, data));
    let text = |line: ScoreLine| {
        let known = ROWS.iter().find(|(id, ..)| *id == line.statistic);
        match known {
            Some((_, ko, _)) if language.korean() && !line.custom => {
                format!("{ko}: {}", line.value)
            }
            _ => line.english,
        }
    };
    Ok(lines.into_iter().map(text).collect())
}

/// Plain-language scope of BN's movement score counters (#408).
pub(super) fn movement_score_note(language: Language) -> &'static str {
    language.text(
        "이동 점수는 수영과 층 이동만 셉니다. 같은 마른 바닥에서의 걷기·달리기는 포함되지 않습니다.",
        "Movement scores count swimming and floor changes only; dry-floor walking/running does not count.",
    )
}

fn list(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let mut list = ListPanel::new("scores", language.text("점수", "Scores"));
    list.passage = Some(Passage::marked(language, movement_score_note(language)));
    list.rows = score_rows(game, language);
    list
}

pub(super) fn score_rows(game: &Session, language: Language) -> Vec<PanelRow> {
    let lines = scores(game, language).unwrap_or_else(|_| {
        vec![language
            .text(
                "점수 자료를 읽지 못했습니다.",
                "The score data could not be read.",
            )
            .to_owned()]
    });
    let empty = lines.is_empty().then(|| {
        language
            .text(
                "이 게임에는 점수가 없습니다.",
                "This game has no valid scores.",
            )
            .to_owned()
    });
    (1..)
        .zip(lines.into_iter().chain(empty))
        .map(|(id, line)| {
            let mut row = PanelRow::new(id, [line.clone()]);
            row.detail = line;
            row
        })
        .collect()
}

/// The memorial of the survivor as it is now, one section after the other.
pub(crate) fn text(game: &Session, language: Language) -> String {
    let tr = |ko, en| language.text(ko, en);
    let view = View {
        language,
        color: false,
    };
    let mission = &game.mission;
    let world = &mission.world;
    let data = world.map().catalog();
    let mut out = Vec::new();
    let section = |out: &mut Vec<String>, title: &str, rows: Vec<String>| {
        out.push(String::new());
        out.push(title.to_owned());
        if rows.is_empty() {
            out.push(format!("  {}", tr("(없음)", "(None)")));
        }
        out.extend(rows.into_iter().map(|row| format!("  {row}")));
    };

    out.push(tr("Rusty Twilight 추모 기록", "Rusty Twilight memorial file").to_owned());
    if let Some(name) = mission.survivor_name() {
        out.push(name.to_owned());
    }
    if let Some(profile) = mission.character() {
        let sex = if profile.female {
            tr("여성", "female")
        } else {
            tr("남성", "male")
        };
        let title = language.profession_title(&profile.title, profile.female);
        out.push(format!(
            "{}: {title} ({sex}, {} {})",
            tr("직업", "Profession"),
            tr("나이", "age"),
            profile.age
        ));
    }
    let played = world
        .seconds_played()
        .saturating_mul(u64::from(crt_core::MOVES_PER_TURN));
    let died = mission.clock().map_or_else(
        || format_time(played, language),
        |now| {
            // Watchless approx_time_label already reports the time of day (#366).
            let time = if world.shows_exact_time() {
                format!("{} {}", super::rest::wall_time(now), language.daylight(now))
            } else {
                crt_core::World::approx_time_label(now, language.korean()).to_owned()
            };
            format!(
                "{} {time} ({})",
                language.year_date(now),
                format_time(played, language)
            )
        },
    );
    out.push(format!("{}: {died}", tr("사망 시각", "Died")));

    // Cause
    let mut cause = Vec::new();
    let victory = victory::memorial_lines(game, language);
    if world.victory().is_some_and(|won| won.sacrificed) {
        cause.extend(victory.first().cloned());
    } else if let Some(death) = world.needs().and_then(|needs| needs.death) {
        cause.push(
            language
                .cause(death)
                .replace(" R 재시작", "")
                .replace(" R to restart.", ""),
        );
    } else {
        let fatal: Vec<_> = world.injuries().map_or_else(Vec::new, |injuries| {
            injuries
                .parts()
                .filter(|(id, part)| part.hp == 0 && matches!(id, BodyPart::Head | BodyPart::Torso))
                .map(|(id, _)| language.body_part(id))
                .collect()
        });
        cause.push(if fatal.is_empty() {
            tr("부상", "Injuries").to_owned()
        } else {
            format!("{}: {}", tr("치명상", "Fatal wound"), fatal.join(", "))
        });
    }
    section(&mut out, tr("사망 원인", "Cause of death"), cause);
    if !victory.is_empty() {
        section(&mut out, tr("승리", "Victory"), victory);
    }

    let hp = match world.injuries() {
        Some(injuries) => injuries
            .parts()
            .map(|(id, part): (BodyPart, _)| {
                format!("{}: {}/{}", language.body_part(id), part.hp, part.max_hp)
            })
            .collect(),
        None => vec![format!("HP: {}", world.hp())],
    };
    section(&mut out, tr("마지막 HP", "Final HP"), hp);

    let abilities = |strength, dexterity, intelligence, perception| {
        format!(
            "{} {strength}  {} {dexterity}  {} {intelligence}  {} {perception}",
            tr("힘", "Str"),
            tr("민첩", "Dex"),
            tr("지능", "Int"),
            tr("지각", "Per"),
        )
    };
    if mission.character().is_some() {
        if let Some(stats) = world
            .controlled_companion()
            .map(|body| body.stats)
            .or_else(|| world.effective_attributes())
        {
            let now = abilities(
                stats.strength,
                stats.dexterity,
                stats.intelligence,
                stats.perception,
            );
            section(&mut out, tr("마지막 능력치", "Final stats"), vec![now]);
        }
    }
    if let Some(profile) = mission.character() {
        let base = profile.stats;
        let base = abilities(
            base.strength,
            base.dexterity,
            base.intelligence,
            base.perception,
        );
        section(&mut out, tr("기본 능력치", "Base stats"), vec![base]);
    }

    let mut messages: Vec<_> = game
        .history
        .rows()
        .take(MESSAGES)
        .map(|(_, entry)| entry.message.text(language).to_owned())
        .collect();
    messages.reverse();
    section(&mut out, tr("마지막 메시지", "Final messages"), messages);

    // BN joins the kinds with the same name and symbol.
    let mut kills = BTreeMap::new();
    let mut people = Vec::new();
    if let Some(stats) = world.statistics() {
        for (id, n) in stats.kills() {
            let (name, symbol) = data
                .monster_definition(id)
                .map_or((id, "?"), |m| (language.monster_name(m), m.symbol.as_str()));
            *kills.entry((name, symbol)).or_insert(0_u64) += n;
        }
        people.extend(
            stats
                .people()
                .map(|(name, n)| (language.resident_name(world, name), n))
                .map(|(name, n)| format!("@ - {n:4} {name} ({})", tr("사람", "person"))),
        );
    }
    let total = kills.values().fold(0_u64, |sum, &n| sum.saturating_add(n));
    let mut rows: Vec<_> = kills
        .iter()
        .map(|((name, symbol), n)| format!("{symbol} - {n:4} {name}"))
        .collect();
    rows.extend(people);
    rows.push(if total == 0 {
        tr("아무것도 죽이지 않았습니다.", "No monsters were killed.").to_owned()
    } else {
        format!("{}: {total}", tr("처치한 괴물 합계", "Total kills"))
    });
    section(&mut out, tr("처치", "Kills"), rows);

    let skills = world.training().map_or_else(Vec::new, |training| {
        training
            .skills
            .keys()
            .map(|id| format!("{}: {}", language.skill(id), training.level(id)))
            .collect()
    });
    section(&mut out, tr("기술", "Skills"), skills);

    let traits = world
        .mutations()
        .map(|m| language.mutation_name(data, &m.id).to_owned())
        .collect();
    section(&mut out, tr("특성", "Traits"), traits);

    let pain = world.perceived_pain();
    let effects = (pain > 0).then(|| format!("{} ({pain})", tr("고통", "Pain")));
    section(
        &mut out,
        tr("남은 상태", "Ongoing effects"),
        effects.into_iter().collect(),
    );

    let mut bionics: Vec<_> = world
        .installed_bionics()
        .map(|(bionic, n)| format!("{} ×{n}", language.bionic_name(data, &bionic.id)))
        .collect();
    if world.bionics_enabled() {
        bionics.push(format!(
            "{}: {}/{} kJ",
            tr("생체 전력", "Bionic power"),
            world.bionic_power_j() / 1000,
            world.bionic_capacity_j() / 1000
        ));
    }
    section(&mut out, tr("바이오닉", "Bionics"), bionics);

    let weapon = world.weapon_instance();
    let worn: Vec<_> = world.worn_armor_ids().collect();
    let name = |id| {
        let it = world.instance(id)?;
        let mut name = view.instance_name(mission, it).to_string();
        if it.count > 1 {
            name.push_str(&format!(" ({})", it.count));
        }
        if let Some(liquid) = world.contents(id) {
            let kind = view.item(mission, liquid.kind).1;
            name.push_str(&format!(" [{kind} ×{}]", liquid.charges));
        }
        Some(name)
    };
    let held = weapon.and_then(name).into_iter().collect();
    section(&mut out, tr("무기", "Weapon"), held);
    let clothes = worn.iter().copied().filter_map(name).collect();
    section(&mut out, tr("착용 장비", "Equipment"), clothes);
    let mut pack = BTreeMap::new();
    for it in world.instances() {
        if it.position.is_none() && Some(it.id) != weapon && !worn.contains(&it.id) {
            if let Some(name) = name(it.id) {
                *pack.entry(name).or_insert(0_u32) += 1;
            }
        }
    }
    let pack = pack
        .into_iter()
        .map(|(name, n)| if n > 1 { format!("{name} [{n}]") } else { name })
        .collect();
    section(&mut out, tr("소지품", "Inventory"), pack);

    let lines = scores(game, language).unwrap_or_default();
    section(&mut out, tr("점수", "Scores"), lines);
    out.push(format!("  {}", movement_score_note(language)));

    if let Some(stats) = world.statistics() {
        let mut marloss = Vec::new();
        for (event, count) in stats.rows() {
            match event {
                crt_core::Happening::MarlossItem { item } => {
                    let name = data
                        .item_kind(item)
                        .map_or(item.as_str(), |kind| view.item(mission, kind).1);
                    let line = if language.korean() {
                        format!("{name} 섭취 ×{count}")
                    } else {
                        format!("Consumed a {name}. ×{count}")
                    };
                    marloss.push(line);
                }
                crt_core::Happening::MarlossThreshold => {
                    marloss.push(
                        tr("말로스 관문을 열었습니다.", "Opened the Marloss Gateway.").to_owned(),
                    );
                }
                _ => {}
            }
        }
        if !marloss.is_empty() {
            section(&mut out, tr("마를로스", "Marloss"), marloss);
        }
    }

    out.push(String::new());
    out.join("\n")
}
