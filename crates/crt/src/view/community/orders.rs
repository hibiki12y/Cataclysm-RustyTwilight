//! List panel views for companion orders and companion gear (N09).

use crt_core::community::{
    Aim, AllyRule, Duty, Engagement, Handover, KitRefusal, Npc, Order, RestView, Rules,
};
use crt_core::overmap::LevelCoord;

use super::super::{
    marks::{Mark, Shape, Tone},
    panels::{ListPanel, PanelRow},
    Language,
};
use crate::controls::{
    community::control,
    community::orders::{DISTANT_ROW_BASE, EVERYONE_ROW, GEAR, GEAR_SHIFT, ORDERS, RULE_SLOTS},
    PanelMenu, Session,
};

fn engagement_label(lang: Language, e: Engagement) -> &'static str {
    match e {
        Engagement::None => lang.text("싸우지 않음", "nobody"),
        Engagement::Close => lang.text("가까운 적", "nearby"),
        Engagement::Weak => lang.text("약한 적", "weak"),
        Engagement::Hit => lang.text("내가 친 적", "my targets"),
        Engagement::All => lang.text("모든 적", "everyone"),
        Engagement::FreeFire => lang.text("자리에서 멀리", "far from the spot"),
        Engagement::NoMove => lang.text("자리에서만", "from the spot"),
    }
}

fn aim_label(lang: Language, a: Aim) -> &'static str {
    match a {
        Aim::WhenConvenient => lang.text("적당히", "as it suits"),
        Aim::Spray => lang.text("난사", "spray"),
        Aim::Precise => lang.text("신중하게", "careful"),
        Aim::StrictlyPrecise => lang.text("아주 신중하게", "very careful"),
    }
}

pub(crate) fn rule_label(lang: Language, rule: AllyRule) -> &'static str {
    use AllyRule::*;
    match rule {
        UseGuns => lang.text("총기 사용", "Use guns"),
        UseGrenades => lang.text("수류탄 사용", "Use grenades"),
        UseSilent => lang.text("조용한 총만", "Silent guns only"),
        AvoidFriendlyFire => lang.text("아군 사선 피하기", "Avoid friendly fire"),
        AllowPickUp => lang.text("물건 줍기", "Pick up items"),
        AllowBash => lang.text("장애물 부수기", "Bash obstacles"),
        AllowSleep => lang.text("피곤하면 자기", "Sleep when tired"),
        AllowComplain => lang.text("불평하기", "Complain"),
        AllowPulp => lang.text("시체 부수기", "Pulp corpses"),
        CloseDoors => lang.text("지나간 문 닫기", "Close doors"),
        FollowClose => lang.text("위험해도 곁에 있기", "Stay close in danger"),
        AvoidDoors => lang.text("문 열지 않기", "Open no doors"),
        HoldTheLine => lang.text("내 옆 문간 비우기", "Keep doorways clear"),
        IgnoreNoise => lang.text("소리 무시", "Ignore noises"),
        ForbidEngage => lang.text("교전 금지", "Do not engage"),
        FollowDistance2 => lang.text("두 칸 거리로 따르기", "Follow at two squares"),
        MoveOwnPace => lang.text("자기 속도로 걷기", "Walk at own pace"),
    }
}

fn flag_text(lang: Language, on: bool) -> &'static str {
    if on {
        lang.text("함", "on")
    } else {
        lang.text("안 함", "off")
    }
}

pub(crate) fn companion_state(lang: Language, npc: &Npc, world: &crt_core::World<'_>) -> String {
    match world.companion_rest(npc.id) {
        Some(RestView::Asleep) => return lang.text("잠듦", "Asleep").to_owned(),
        Some(RestView::Lying) => return lang.text("눕는 중", "Lying down").to_owned(),
        Some(RestView::Seeking(_)) | None => {}
    }
    if let Some(place) = world.companion_place(npc.id) {
        if npc.duty == Duty::Follow && npc.position != place {
            return format!(
                "{} {},{}",
                lang.text("이동 중", "Going to"),
                place.x,
                place.y
            );
        }
    }
    match npc.duty {
        Duty::Guard => lang.text("지키는 중", "Guarding").to_owned(),
        Duty::Follow => lang.text("동행", "Following").to_owned(),
        Duty::Settled => lang.text("정착", "Settled").to_owned(),
        Duty::Forage => lang.text("채집", "Foraging").to_owned(),
    }
}

pub(crate) fn orders_list(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let mut list = ListPanel::new(ORDERS.id, tr("동료 명령", "Companion orders"));
    let companions: Vec<&Npc> = world.npcs().filter(|n| world.obeys_player(n.id)).collect();
    let selected_npc = menu.row.and_then(|r| {
        if r == EVERYONE_ROW || r >= DISTANT_ROW_BASE {
            None
        } else {
            Some((r / RULE_SLOTS) as u32)
        }
    });
    let listeners = world.commands_heard_by(Order::Danger);
    list.rows.push(PanelRow::new(
        EVERYONE_ROW,
        [
            tr("모두", "Everyone").to_owned(),
            format!("{}{}", listeners.len(), tr("명", "")),
            String::new(),
        ],
    ));
    let player = world.player();
    for npc in &companions {
        let state = companion_state(language, npc, world);
        let where_text = if npc.zone == world.active_zone() {
            if world.can_see(npc.position) {
                let d = npc
                    .position
                    .x
                    .abs_diff(player.x)
                    .max(npc.position.y.abs_diff(player.y));
                format!("{d}")
            } else {
                tr("시야 밖", "Out of sight").to_owned()
            }
        } else if game.mission.scenario_world() {
            language.scenario_place(&game.mission, &npc.zone, npc.position)
        } else if game.mission.scenario_region().is_some() {
            match LevelCoord::travel_zone(&npc.zone) {
                Some(LevelCoord { region, z }) => {
                    let name = language.region(&game.mission, region);
                    format!("{name} ({},{}) Z{z:+}", region.x, region.y)
                }
                None => tr("다른 지역", "Elsewhere").to_owned(),
            }
        } else {
            npc.zone.clone()
        };
        list.rows.push(PanelRow::new(
            u64::from(npc.id) * RULE_SLOTS,
            [
                control::shown_name(world, npc.id, &npc.name, language),
                state,
                where_text,
            ],
        ));
        if selected_npc == Some(npc.id) {
            if let Some(place) = world.companion_place(npc.id) {
                if npc.zone == world.active_zone() {
                    list.marks.push(Mark {
                        at: place,
                        shape: Shape::Frame,
                        tone: Tone::Good,
                        glyph: None,
                    });
                }
            }
            push_rule_rows(&mut list, npc, language);
        }
    }
    for distant in world.distant_followers() {
        let state = if distant.follows {
            tr("지역 밖 · 동행", "Away · Follow")
        } else {
            tr("지역 밖 · 대기", "Away · Guard")
        };
        let z = if distant.abs[2] == 0 {
            "Z0".to_owned()
        } else {
            format!("Z{:+}", distant.abs[2])
        };
        let where_text = format!("({}, {}) {z}", distant.abs[0], distant.abs[1]);
        let mut row = PanelRow::new(
            DISTANT_ROW_BASE + u64::from(distant.id as u32),
            [distant.name, state.to_owned(), where_text],
        );
        row.enabled = false;
        list.rows.push(row);
    }
    let active_row = menu.row.unwrap_or(EVERYONE_ROW);
    let on_distant = active_row >= DISTANT_ROW_BASE;
    let on_rule = !on_distant && active_row != EVERYONE_ROW && active_row % RULE_SLOTS > 0;
    if on_distant {
        return list;
    }
    if on_rule {
        list.action('.', tr("바꾸기", "Change"));
        let slot = active_row % RULE_SLOTS;
        if (5..=21).contains(&slot) {
            let rule = Rules::ALL_RULES[(slot - 5) as usize];
            if matches!(
                rule,
                AllyRule::UseGuns
                    | AllyRule::AllowPulp
                    | AllyRule::ForbidEngage
                    | AllyRule::FollowClose
                    | AllyRule::AllowSleep
            ) {
                list.action('t', tr("임시 명령", "For now"));
            }
            if rule == AllyRule::FollowClose {
                list.action('f', tr("멀리 움직이기", "Move freely for now"));
            }
        }
    } else {
        list.action('m', tr("이동시키기", "Send to a square"));
        list.action('g', tr("지키기", "Guard here"));
        let offer_follow = if active_row == EVERYONE_ROW {
            companions.iter().any(|n| n.duty == Duty::Guard)
        } else {
            let id = (active_row / RULE_SLOTS) as u32;
            companions
                .iter()
                .find(|n| n.id == id)
                .is_some_and(|n| n.duty == Duty::Guard)
        };
        if offer_follow {
            list.action('f', tr("따라오기", "Follow me"));
        }
        list.action('d', tr("위험 신호", "Danger"));
        let needs_awake = companions.iter().any(|n| {
            world.companion_rest(n.id) == Some(RestView::Asleep)
                || n.rules().forced.get(&AllyRule::AllowSleep) != Some(&false)
        });
        if needs_awake {
            list.action('n', tr("깨우기", "Stay awake"));
        }
        list.action('c', tr("임시 명령 해제", "As you were"));
        if active_row != EVERYONE_ROW {
            control::offer(&mut list, world, (active_row / RULE_SLOTS) as u32, language);
        }
        if active_row != EVERYONE_ROW && companions.len() > 1 {
            list.action('y', tr("규칙을 모두에게", "Copy rules to all"));
        }
    }
    list
}

fn push_rule_rows(list: &mut ListPanel, npc: &Npc, lang: Language) {
    let rules = npc.rules();
    let base = u64::from(npc.id) * RULE_SLOTS;
    let idle_mark = lang.text("아직 효과 없음", "no effect yet");
    let forced_mark = lang.text("임시", "for now");
    list.rows.push(PanelRow::new(
        base + 1,
        [
            lang.text("교전 범위", "Engage").to_owned(),
            engagement_label(lang, rules.engagement).to_owned(),
            String::new(),
        ],
    ));
    list.rows.push(PanelRow::new(
        base + 2,
        [
            lang.text("조준", "Aim").to_owned(),
            aim_label(lang, rules.aim).to_owned(),
            String::new(),
        ],
    ));
    list.rows.push(PanelRow::new(
        base + 3,
        [
            lang.text("바이오닉 예비 전력", "CBM reserve").to_owned(),
            format!("{}%", rules.reserve),
            idle_mark.to_owned(),
        ],
    ));
    list.rows.push(PanelRow::new(
        base + 4,
        [
            lang.text("충전 기준", "CBM recharge").to_owned(),
            format!("{}%", rules.recharge),
            idle_mark.to_owned(),
        ],
    ));
    for (i, &rule) in Rules::ALL_RULES.iter().enumerate() {
        let effective = rules.allows(rule);
        let usual = rules.on.contains(&rule);
        let mut value = if let Some(&forced) = rules.forced.get(&rule) {
            format!(
                "{} ({} {})",
                flag_text(lang, forced),
                lang.text("평소", "usually"),
                flag_text(lang, usual)
            )
        } else {
            flag_text(lang, effective).to_owned()
        };
        if rule == AllyRule::AllowPickUp && !rules.pickup.is_empty() {
            value = format!(
                "{value} ({} {})",
                lang.text("목록", "list"),
                rules.pickup.len()
            );
        }
        let mark = if rules.forced.contains_key(&rule) {
            forced_mark.to_owned()
        } else if Rules::idle(rule) {
            idle_mark.to_owned()
        } else {
            String::new()
        };
        list.rows.push(PanelRow::new(
            base + 5 + i as u64,
            [rule_label(lang, rule).to_owned(), value, mark],
        ));
    }
}

pub(crate) fn gear_refusal(refusal: KitRefusal) -> (String, String) {
    match refusal {
        KitRefusal::CannotLetGo => (
            "놓을 수 없는 물건이다".into(),
            "You cannot let go of it".into(),
        ),
        KitRefusal::Dangerous => (
            "위험한 물건은 받지 않는다".into(),
            "Too dangerous to take".into(),
        ),
        KitRefusal::Temporary => ("곧 사라질 물건이다".into(), "It will vanish soon".into()),
        KitRefusal::NoWeapon => ("무기가 아니다".into(), "Not a weapon".into()),
        KitRefusal::WeakerWeapon { new, held } => (
            format!("지금 무기가 더 낫다 ({new} / {held})"),
            format!("The current weapon is better ({new} / {held})"),
        ),
        KitRefusal::NotClothing => ("입을 수 없다".into(), "It cannot be worn".into()),
        KitRefusal::NoRoom { free_ml } => (
            format!("넣을 곳이 없다 (여유 {free_ml} ml)"),
            format!("No space ({free_ml} ml left)"),
        ),
        KitRefusal::TooHeavy => ("너무 무겁다".into(), "Too heavy".into()),
        KitRefusal::CannotWear(why) => {
            let (ko, en) = crate::view::layers::wear_denial_words(why);
            (ko.into(), en.into())
        }
        KitRefusal::HeldFast => ("손에서 뗄 수 없다".into(), "It cannot be let go".into()),
        KitRefusal::Asleep => ("자고 있다".into(), "Asleep".into()),
        KitRefusal::OutOfReach => ("손이 닿지 않는다".into(), "Out of reach".into()),
    }
}

pub(crate) fn gear_list(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let mut list = ListPanel::new(GEAR.id, tr("동료 장비", "Companion gear"));
    let neighbours: Vec<&Npc> = world
        .npcs()
        .filter(|n| {
            world.obeys_player(n.id)
                && n.zone == world.active_zone()
                && world.npc_in_reach(n)
                && world.companion_rest(n.id) != Some(RestView::Asleep)
        })
        .collect();
    let Some(&active) = menu
        .row
        .and_then(|r| {
            neighbours
                .iter()
                .find(|n| u64::from(n.id) == r / GEAR_SHIFT)
        })
        .or(neighbours.first())
    else {
        return list;
    };
    let item_label = |kind: crt_core::Item| language.item_name_of(world, kind).to_owned();
    for npc in &neighbours {
        let Some(header_id) = u64::from(npc.id).checked_mul(GEAR_SHIFT) else {
            continue;
        };
        let (free_ml, free_mg) = world.companion_room(npc.id);
        let room = format!(
            "{} {:.2} L, {:.1} kg",
            tr("여유", "room"),
            free_ml as f64 / 1000.0,
            free_mg as f64 / 1_000_000.0
        );
        list.rows.push(PanelRow::new(
            header_id,
            [npc.name.clone(), room, String::new()],
        ));
        if npc.id != active.id {
            continue;
        }
        if let Some(gear) = npc.gear.as_ref() {
            if let Some(id) = gear.weapon.filter(|&i| i < GEAR_SHIFT) {
                let name = world
                    .cargo_item(id)
                    .map(|c| item_label(c.kind))
                    .unwrap_or_default();
                let mut row = PanelRow::new(
                    header_id + id,
                    [name, tr("무기", "held").to_owned(), String::new()],
                );
                if let Err(r) = world.companion_can_take(npc.id, id) {
                    let (ko, en) = gear_refusal(r);
                    row.enabled = false;
                    row.detail = language.text(&ko, &en).to_owned();
                }
                list.rows.push(row);
            }
            for &id in gear.worn.iter().filter(|&&i| i < GEAR_SHIFT) {
                let name = world
                    .cargo_item(id)
                    .map(|c| item_label(c.kind))
                    .unwrap_or_default();
                let mut row = PanelRow::new(
                    header_id + id,
                    [name, tr("착용 중", "worn").to_owned(), String::new()],
                );
                row.enabled = false;
                list.rows.push(row);
            }
            for &id in gear.carried.iter().filter(|&&i| i < GEAR_SHIFT) {
                let name = world
                    .cargo_item(id)
                    .map(|c| item_label(c.kind))
                    .unwrap_or_default();
                list.rows.push(PanelRow::new(
                    header_id + id,
                    [name, tr("가방", "carried").to_owned(), String::new()],
                ));
            }
        }
        for it in world
            .instances()
            .filter(|it| it.position.is_none() && it.id < GEAR_SHIFT)
        {
            let name = item_label(it.kind);
            let carry = world.handover(npc.id, it.id, Handover::Carry);
            let wield = world.handover(npc.id, it.id, Handover::Wield);
            let wear = world.handover(npc.id, it.id, Handover::Wear);
            let mut row = PanelRow::new(
                header_id + it.id,
                [name, tr("내 물건", "yours").to_owned(), String::new()],
            );
            if let Err(r) = carry.as_ref().or(wield.as_ref()).or(wear.as_ref()) {
                let (ko, en) = gear_refusal(*r);
                row.enabled = false;
                row.detail = language.text(&ko, &en).to_owned();
            }
            list.rows.push(row);
        }
    }
    list.action('.', tr("받기 / 맡기기", "Take / Give to carry"));
    list.action('e', tr("들게 하기", "Give to wield"));
    list.action('a', tr("입히기", "Give to wear"));
    list
}
