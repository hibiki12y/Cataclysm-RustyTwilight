//! The use menu as list data, and what the game says after a use.
use crt_core::{
    Item, ItemUse, ToolEffect, Transform, UseAction, UseDenial, UseReport, UseRule, World,
};

use super::{marks::Tone, panels::ListPanel, panels::PanelRow, seconds, Language};
use crate::{
    controls::{
        uses::{row, PANEL},
        PanelMenu, Session,
    },
    messages::Message,
};

/// Korean names for the menu texts of BN. Another text stays in English.
const LABELS: &[(&str, &str)] = &[
    ("Activate", "작동"),
    ("Activate Flashlight", "손전등 켜기"),
    ("Arm mininuke", "소형 핵폭탄 장전하기"),
    ("Close cover", "덮개 닫기"),
    ("Collapse", "접기"),
    ("Cover head", "머리 덮기"),
    ("Cover mouth", "입 가리기"),
    ("Disarm bomb", "폭탄 해체"),
    ("Expand", "펼치기"),
    ("Extend", "늘이기"),
    ("Extinguish", "불 끄기"),
    ("Light", "불 켜기"),
    ("Light candy", "로켓 캔디에 불 붙이기"),
    ("Light fuse", "도화선에 불 붙이기"),
    ("Light rag", "천에 불 붙이기"),
    ("Light torch", "횃불 붙이기"),
    ("Light up", "불 붙이기"),
    ("Light wood", "장작에 불 붙이기"),
    ("Listen to music", "음악 듣기"),
    ("Loosen", "느슨하게 하기"),
    ("Loosen Limbs", "활대 풀기"),
    ("Loosen Limbs (low)", "활대 풀기 (약)"),
    ("Loosen Limbs (medium)", "활대 풀기 (중)"),
    ("Lower", "내리기"),
    ("Plug in", "끼우기"),
    ("Open cover", "덮개 열기"),
    ("Pull pin", "안전핀 뽑기"),
    ("Put in the lenses", "렌즈 끼기"),
    ("Raise", "올리기"),
    ("Retract", "줄이기"),
    ("Roll up", "말아 두기"),
    ("Strike the striker", "점화하기"),
    ("Switch mode", "방식 바꾸기"),
    ("Tighten", "조이기"),
    ("Tighten Limbs (high)", "활대 조이기 (강)"),
    ("Tighten Limbs (medium)", "활대 조이기 (중)"),
    ("Tighten Limbs", "활대 조이기"),
    ("Tip", "젖히기"),
    ("Transform", "바꾸기"),
    ("Turn off", "끄기"),
    ("Turn off flashlight", "손전등 끄기"),
    ("Turn on", "켜기"),
    ("Turn on flashlight", "손전등 켜기"),
    ("Turn on screen light", "화면 켜기"),
    ("Unplug", "빼기"),
    ("Unroll", "펴기"),
    ("Unwrap badge", "배지 포장 뜯기"),
    ("Unzip", "지퍼 열기"),
    ("Wrap tighter", "더 단단히 감기"),
    ("Zip up", "지퍼 올리기"),
];

/// Tool qualities that a use asks for, with BN's name. Others show their id.
const QUALITIES: &[(&str, &str, &str)] =
    &[("SCREW_FINE", "정밀 나사 돌리기", "fine screw driving")];

fn label(language: Language, english: &str) -> String {
    let known = LABELS
        .iter()
        .find(|(en, _)| en.eq_ignore_ascii_case(english));
    let korean = known.map_or(english, |&(_, ko)| ko);
    language.text(korean, english).to_owned()
}

fn name<'a>(world: &'a World, kind: Item) -> &'a str {
    let def = world.item_definition(kind);
    def.map_or(world.item_id(kind), |def| &def.name)
}

/// BN writes the name of the item as `%s` or `%1$s`.
fn filled(text: &str, name: &str) -> String {
    text.replace("%1$s", "%s").replace("%s", name)
}

pub(crate) fn list(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let uses = world.item_uses();
    let title = if uses.is_empty() {
        tr(
            "물품 사용: 사용할 물품이 없습니다",
            "Use item: nothing to use",
        )
    } else {
        tr("물품 사용", "Use item")
    };
    let mut list = ListPanel::new(PANEL.id, title);
    list.rows = uses
        .iter()
        .filter_map(|it| {
            let state = match (&it.denial, it.equipped) {
                (Some(_), _) => tr("불가", "No").to_owned(),
                (None, true) => tr("장비 중", "In use").to_owned(),
                (None, false) => format!("×{}", it.count),
            };
            let action = label(language, it.label);
            let cells = [name(world, it.kind).to_owned(), action.clone(), state];
            let mut entry = PanelRow::new(row(it)?, cells);
            entry.enabled = it.denial.is_none();
            // The table can shorten a long name or action. Here both are whole.
            let detail = match &it.denial {
                Some(denial) => reason(language, world, it, denial),
                None => preview(language, world, it),
            };
            entry.detail = format!("{action}: {detail}");
            Some(entry)
        })
        .collect();
    list.action('.', tr("사용", "Use"));
    list
}

/// The change of the item that the action itself makes.
fn change(rule: &UseRule) -> Option<&Transform> {
    match rule {
        UseRule::Transform(rule) => Some(rule),
        UseRule::SetTransform(set) => Some(&set.change),
        UseRule::SetTransformed(set) => Some(&set.change),
        UseRule::Drug(_) | UseRule::Practice(_) | UseRule::Instrument(_) => None,
        UseRule::Untyped | UseRule::Invalid(_) => None,
    }
}

/// What a tool would do while it runs, which CRT cannot do yet.
fn effect(effect: ToolEffect) -> (&'static str, &'static str) {
    match effect {
        ToolEffect::Explosion => ("폭발", "an explosion"),
        ToolEffect::Fire => ("화염", "a fire"),
        ToolEffect::Saw => ("톱", "a running saw"),
        ToolEffect::Music => ("MP3 음악", "MP3 music"),
        ToolEffect::Ups => ("UPS 전원", "UPS power"),
        ToolEffect::NightSight => ("켜진 동안의 시야 효과", "night sight"),
        ToolEffect::Diving => ("재호흡기", "a rebreather"),
        ToolEffect::Heat => ("열과 연기", "heat and smoke"),
        ToolEffect::Timer => ("시한 장치", "a timer"),
        ToolEffect::Fuel => ("연료", "its fuel"),
        ToolEffect::Other => ("켜진 동안의 효과", "an effect while on"),
    }
}

/// The result, its time and its price, before the player decides.
fn preview(language: Language, world: &World, it: &ItemUse) -> String {
    let tr = |ko, en| language.text(ko, en);
    let Some(rule) = change(&it.action.rule) else {
        return String::new();
    };
    let target = world.map().catalog().item_kind(&rule.target);
    let target = target.map_or(rule.target.as_str(), |kind| name(world, kind));
    let mut parts = vec![format!("{} → {target}", name(world, it.kind))];
    parts.push(if rule.moves == 0 {
        tr("시간 없음", "no time").to_owned()
    } else {
        format!(
            "{} {}{}",
            tr("시간", "time"),
            seconds(world.elapsed_cost(rule.moves).into()),
            tr("초", "s")
        )
    });
    if rule.transform_charges > 0 {
        parts.push(format!(
            "{} {}",
            tr("충전량", "charges"),
            rule.transform_charges
        ));
    }
    if it.one_way {
        parts.push(
            tr(
                "이 메뉴로는 되돌릴 수 없습니다.",
                "This menu cannot undo it.",
            )
            .to_owned(),
        );
    }
    parts.join("   ")
}

fn reason(language: Language, world: &World, it: &ItemUse, denial: &UseDenial) -> String {
    let item = name(world, it.kind);
    let rule = change(&it.action.rule);
    let own = |text: Option<&String>, usual: &str| filled(text.map_or(usual, |t| t), item);
    let (ko, en) = match denial {
        UseDenial::NotWorn => (
            "먼저 착용해야 합니다.".to_owned(),
            format!("You need to wear the {item} before activating it."),
        ),
        UseDenial::NotWielded => (
            "먼저 손에 들어야 합니다.".to_owned(),
            format!("You need to wield the {item} before activating it."),
        ),
        UseDenial::NeedsCharges(n) => (
            format!("충전량이 {n} 이상 필요합니다."),
            format!(
                "Needs at least {n} charge{}.",
                if *n == 1 { "" } else { "s" }
            ),
        ),
        UseDenial::Empty => (
            "충전량이 부족합니다.".to_owned(),
            own(
                rule.and_then(|r| r.need_charges_message.as_ref()),
                "The %s is empty!",
            ),
        ),
        UseDenial::NoFire => (
            "불이 필요합니다.".to_owned(),
            own(
                rule.and_then(|r| r.need_fire_message.as_ref()),
                "You need a source of fire!",
            ),
        ),
        UseDenial::Underwater => (
            "물속에서는 사용할 수 없습니다.".to_owned(),
            "This item cannot be used while underwater.".to_owned(),
        ),
        UseDenial::Tools(missing) => {
            let names = |language: Language| {
                let name = |(id, level): &(String, i16)| {
                    let known = QUALITIES.iter().find(|q| q.0 == id.as_str());
                    let text = known.map_or(id.as_str(), |q| language.text(q.1, q.2));
                    format!("{text} {level}")
                };
                missing.iter().map(name).collect::<Vec<_>>().join(", ")
            };
            (
                format!("가까이에 도구가 필요합니다: {}", names(Language::Ko)),
                format!("You need a tool with {}.", names(Language::En)),
            )
        }
        UseDenial::Equipped => (
            "바뀐 물품은 그대로 장비할 수 없습니다. 먼저 벗거나 내려놓으세요.".to_owned(),
            "The result cannot stay equipped. Take it off or stow it first.".to_owned(),
        ),
        UseDenial::NoRoom => (
            "바뀐 물품을 넣을 공간이 부족합니다.".to_owned(),
            "There is no room to carry the result.".to_owned(),
        ),
        UseDenial::KeepsState => (
            "내용물, 부착물 또는 손상 때문에 바꿀 수 없습니다.".to_owned(),
            "Its contents, attachments or damage prevent this.".to_owned(),
        ),
        UseDenial::MainPiece => (
            "본체를 작동해서 켜세요.".to_owned(),
            "Activate via main piece.".to_owned(),
        ),
        UseDenial::Unsupported(what) => {
            let (ko, en) = effect(*what);
            (
                format!("아직 지원하지 않습니다: {ko}"),
                format!("Not supported yet: {en}."),
            )
        }
        UseDenial::VisionFine => (
            "시력은 이미 괜찮습니다.".to_owned(),
            "Your vision is fine already.".to_owned(),
        ),
        UseDenial::Conjured => (
            "마법으로 만든 물품은 바꿀 수 없습니다.".to_owned(),
            "A conjured item cannot change.".to_owned(),
        ),
    };
    language.text(&ko, &en).to_owned()
}

/// BN's own message in English, and what happened in Korean.
pub(crate) fn done(world: &World, report: UseReport, action: &UseAction) -> Message {
    let (before, after) = (name(world, report.before), name(world, report.after));
    if action.action == "CONTACTS" {
        let korean = format!("{before}: 눈에 끼웠습니다.");
        let english = format!("You put the {before} in your eyes.");
        return Message::new(Tone::Good, &korean, &english);
    }
    let english = change(&action.rule)
        .and_then(|rule| rule.message.as_ref())
        .map(|text| filled(text, before));
    let english = english.unwrap_or_else(|| format!("{before} → {after}"));
    let korean = match action.label.as_deref() {
        Some(text) => format!("{}: {before} → {after}", label(Language::Ko, text)),
        None => format!("{before} → {after}"),
    };
    Message::new(Tone::Good, &korean, &english)
}
