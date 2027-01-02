//! The use menu as list data, and what the game says after a use.
pub(crate) mod actions;

use crt_core::{
    CareReport, CarrierDenial, CarrierOutcome, CarrierReport, CombatToolOutcome, CombatToolReport,
    FishingDenial, Item, ItemUse, ToolEffect, Transform, UseAction, UseDenial, UseReport, UseRule,
    World, CAMERA_WIPE_SLOT,
};

use super::{
    marks::Tone,
    names::{bn_message, said_languages, said_name},
    panels::ListPanel,
    panels::PanelRow,
    seconds, Language,
};
use crate::{
    controls::{
        gadget_uses, tool_uses, treatment_choices,
        uses::{consumed_use, gear_row, page_item, row, traps, used_action, PANEL},
        PanelMenu, Session,
    },
    messages::Message,
};

/// Korean names for the menu texts of BN. Another text stays in English.
const LABELS: &[(&str, &str)] = &[
    ("Ask", "묻기"),
    ("Flip", "뒤집기"),
    ("Configure Painter", "칠하기 설정"),
    ("Fold", "접기"),
    ("Unfold", "펼쳐놓기"),
    ("Get content", "내용물 꺼내기"),
    ("Install bionic", "바이오닉 설치"),
    ("Mask scent", "체취 가리기"),
    ("Create a moving hologram", "움직이는 홀로그램 생성"),
    ("Take specimen sample", "복제 대상 샘플 획득"),
    (
        "Extract data from memory banks",
        "기억 저장소에서 정보 추출하기",
    ),
    ("Read", "읽기"),
    ("Shave", "면도"),
    ("Trim the hair", "머리 깎기"),
    ("Make it talk", "말 시키기"),
    ("Pack an item", "물품 접기"),
    ("Ring", "울리기"),
    ("Roll die", "주사위 굴리기"),
    ("Unpack", "개봉"),
    ("Activate", "사용하기"),
    ("Activate Flashlight", "손전등 활성화"),
    ("Capture/place", "포획/배치하기"),
    ("Arm mininuke", "소형핵 작동"),
    ("Breathe from it", "들이쉬기"),
    ("Cauterize", "지지기"),
    ("Cast spell", "주문 시전"),
    ("Close cover", "덮개 닫기"),
    ("Collapse", "접기"),
    ("Consume", "섭취하기"),
    ("Cover head", "머리 덮기"),
    ("Cover mouth", "입 덮기"),
    ("Deploy", "설치하기"),
    ("Detonate", "폭파"),
    ("Disarm bomb", "폭탄 신관 비활성화"),
    ("Draw blood", "피 뽑기"),
    ("Electronic handcuffs", "전자 수갑"),
    ("Expand", "펼치기"),
    ("Feed it to a person", "사람에게 먹이기"),
    ("Fish", "낚시하기"),
    ("Extend", "펼치기"),
    ("Extinguish", "끄기"),
    ("Heal", "치료"),
    ("Inhale", "흡인하기"),
    ("Inject", "주사하기"),
    ("Light", "불붙이기"),
    ("Light candy", "불붙이기"),
    ("Light fuse", "도화선 점화"),
    ("Light rag", "불 붙이기"),
    ("Light torch", "횃불 점화"),
    ("Light up", "불 붙이기"),
    ("Light wood", "불 붙이기"),
    ("Listen to music", "음악 듣기"),
    ("Loosen", "풀기"),
    ("Loosen Limbs", "장력 줄이기"),
    ("Loosen Limbs (low)", "장력 최저 수준으로 줄이기"),
    ("Loosen Limbs (medium)", "장력 중간 수준으로 줄이기"),
    ("Lower", "내리기"),
    ("Make noise", "소리 내기"),
    ("Meditate", "명상"),
    ("Place", "설치하기"),
    ("Play a game", "게임하기"),
    ("Play a video game", "비디오 게임하기"),
    ("Play music", "연주하기"),
    ("Plug in", "귀마개 끼기"),
    ("Open cover", "덮개 열기"),
    ("Open pocket dimension", "주머니 차원 열기"),
    ("Practise", "연습하기"),
    ("Pull pin", "핀 뽑기"),
    ("Put in the lenses", "렌즈 끼기"),
    ("Put up", "세우기"),
    ("Raise", "올리기"),
    ("Release pheromones", "페로몬 분사"),
    ("Retract", "접기"),
    ("Roll up", "말아 올리기"),
    ("Strike the striker", "플레어 점화부 점화"),
    ("Switch regulator", "조절기 여닫기"),
    ("Switch mode", "형태 변경"),
    ("Take a photo", "사진 찍기"),
    ("Tazer", "전기충격기"),
    ("Tighten", "조이기"),
    ("Tighten Limbs (high)", "장력 최고 수준으로 늘리기"),
    ("Tighten Limbs (medium)", "장력 중간 수준으로 늘리기"),
    ("Tighten Limbs", "장력 늘리기"),
    ("Tip", "기울이기"),
    ("Toggle UPS charging", "UPS 충전 전환"),
    ("Transform", "바꾸기"),
    ("Turn off", "끄기"),
    ("Turn off flashlight", "손전등 앱 끄기"),
    ("Turn on", "켜기"),
    ("Turn on flashlight", "손전등 앱 켜기"),
    ("Turn on screen light", "화면 켜기"),
    ("Unplug", "귀마개 빼기"),
    ("Unroll", "풀기"),
    ("Unwrap badge", "배지 개봉"),
    ("Unzip", "지퍼 내리기"),
    ("Use towel", "수건으로 닦기"),
    ("Wipe storage", "저장 공간 지우기"),
    ("Wrap tighter", "싸매기"),
    ("Zip up", "지퍼 올리기"),
];

/// Tool qualities that a use asks for, with BN's name. Others show their id.
const QUALITIES: &[(&str, &str, &str)] =
    &[("SCREW_FINE", "정밀 나사 돌리기", "fine screw driving")];

/// How BN asks for the square of a use.
const QUESTIONS: &[(&str, &str, &str)] = &[
    (
        "cast_spell",
        "주문을 어디에 시전합니까?",
        "Cast spell where?",
    ),
    ("firestarter", "어디를 밝힙니까?", "Light where?"),
    ("deploy_furn", "어디에 설치합니까?", "Deploy where?"),
    ("place_npc", "어디에 배치합니까?", "Place where?"),
    ("inscribe", "어디에 씁니까?", "Write where?"),
    ("paint_stuff", "어디에 스프레이를 뿌립니까?", "Spray where?"),
    ("LADDER", "어디에 사다리를 둡니까?", "Put the ladder where?"),
    (
        "EXTINGUISHER",
        "어디에 스프레이를 뿌립니까?",
        "Spray where?",
    ),
    ("TAZER", "어디에 전기충격을 줍니까?", "Shock where?"),
    ("TAZER2", "어디에 전기충격을 줍니까?", "Shock where?"),
];

/// The question over the map while the player chooses a square, or the name
/// of the use when BN has no fixed words.
fn question(world: &World, menu: &PanelMenu, language: Language) -> Option<String> {
    if let Some(title) = tool_uses::title(world, menu, language) {
        return Some(title);
    }
    menu.cursor?;
    let action = used_action(world, menu.row?)?;
    if action == traps::ACTION {
        return traps::where_to(world, menu.row?, language);
    }
    let &(_, ko, en) = QUESTIONS.iter().find(|(id, ..)| *id == action)?;
    Some(language.text(ko, en).to_owned())
}

fn label(language: Language, english: &str) -> String {
    if let Some(found) = language.lookup_inline(english, None, None) {
        return found.to_owned();
    }
    let known = LABELS
        .iter()
        .find(|(en, _)| en.eq_ignore_ascii_case(english));
    let korean = known.map_or(english, |&(_, ko)| ko);
    language.text(korean, english).to_owned()
}

fn name<'a>(language: Language, world: &'a World, kind: Item) -> &'a str {
    super::names::said_name(language, world, kind)
}

/// BN writes the name of the item as `%s` or `%1$s`.
fn filled(text: &str, name: &str) -> String {
    crate::translate::format_printf(text, &[name])
}

/// BN names the strength of a dressing in words.
pub(crate) fn strength(language: Language, level: i32) -> &'static str {
    let (ko, en) = match level {
        ..=2 => ("매우 나쁨", "very poor"),
        3..=4 => ("나쁨", "poor"),
        5..=6 => ("보통", "average"),
        7..=8 => ("좋음", "good"),
        9..=10 => ("매우 좋음", "very good"),
        11..=12 => ("훌륭함", "great"),
        13..=14 => ("탁월함", "outstanding"),
        _ => ("완벽함", "perfect"),
    };
    language.text(ko, en)
}

/// The words of a note of the turn, for a message of a use.
pub(crate) fn note_words(language: Language, world: &World, note: crt_core::DoseNote) -> String {
    super::needs::dose_note_words(language, world, note)
}

pub(crate) fn list(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    if let Some(page) = gadget_uses::page(game, menu, language) {
        return page;
    }
    if let Some(page) = tool_uses::page(game, menu, language) {
        return page;
    }
    if let Some(page) = menu.pages.last() {
        if let Some(item) = page_item(page.key) {
            return item_list(game, menu, language, item);
        }
        return super::gear::page(game, page.key, menu, language);
    }
    main_list(game, menu, language, &game.mission.world.item_uses())
}

/// BN `Character::invoke_item`: only the uses of the chosen item.
fn item_list(game: &Session, menu: &PanelMenu, language: Language, item: u64) -> ListPanel {
    let world = &game.mission.world;
    let mut uses = world.item_uses();
    uses.retain(|it| it.item == item);
    let mut list = main_list(game, menu, language, &uses);
    list.rows.retain(|row| {
        let owner = tool_uses::row_item(row.id);
        let owner = owner.or_else(|| crate::controls::gear::entry_item(row.id));
        owner.map_or(true, |id| id == item)
    });
    for row in &mut list.rows {
        row.cells.remove(0);
    }
    // The question for a square takes the place of the one for the use.
    let asked = question(world, menu, language).is_some() || list.rows.is_empty();
    if let Some(it) = world.instance(item).filter(|_| !asked) {
        let name = name(language, world, it.kind);
        list.title = language
            .text(
                &format!("{name}: 무엇을 하시겠습니까?"),
                &format!("What to do with your {name}?"),
            )
            .to_owned();
    }
    list
}

/// The reason that the use list shows for `it`, if it is refused.
pub(crate) fn refusal(language: Language, world: &World, it: &ItemUse) -> Option<String> {
    Some(reason(language, world, it, it.denial.as_ref()?))
}

/// Actions whose refusals BN knows before the choice (`can_use`).
const CHECKED: [&str; 6] = [
    "cauterize",
    "fireweapon_off",
    "install_bionic",
    "musical_instrument",
    "paint_stuff",
    "prospect_pick",
];

/// Whether BN draws the item gray, so that it cannot be chosen
/// (`inventory_ui.cpp`, `get_input`). All other uses are chosen, say why they
/// fail and close the window. The reasons that only CRT has stay gray.
fn listed_gray(it: &ItemUse) -> bool {
    use UseDenial::*;
    it.denial.as_ref().is_some_and(|denial| match denial {
        NeedsCharges(_) | Tools(_) | MainPiece | Incompatible => true,
        Unsupported(_) | Equipped | NoRoom | KeepsState | Conjured => true,
        Underwater if matches!(it.action.rule, UseRule::Transform(_)) => true,
        _ => CHECKED.contains(&it.action.action.as_str()),
    })
}

/// The names in `item_actions.json` of what a survivor swallows.
fn consumed_label(language: Language, action: &UseAction) -> String {
    let (ko, en) = match action.action.as_str() {
        _ if action.label.is_some() => {
            return label(language, action.label.as_deref().unwrap_or_default())
        }
        "INHALER" => ("흡인하기", "Inhale"),
        "FLUMED" => ("복용하기", "Take"),
        "BLECH" | "BLECH_BECAUSE_UNCLEAN" => ("마시기", "Drink"),
        _ => ("섭취하기", "Consume"),
    };
    language.text(ko, en).to_owned()
}

/// BN `activatable_inventory_preset`: the ACTION cell and why an item with a
/// single use refuses it now. `uses` holds the uses of all items.
pub(crate) fn purpose(
    game: &Session,
    uses: &[ItemUse],
    id: u64,
    language: Language,
) -> (String, Option<String>) {
    let world = &game.mission.world;
    let own: Vec<_> = uses.iter().filter(|it| it.item == id).collect();
    let gear = gear_row(world, id);
    let mut tools = tool_uses::rows(world, language);
    tools.retain(|row| tool_uses::row_item(row.id) == Some(id));
    if let Some(tool) = tools.pop() {
        if !own.is_empty() || gear.is_some() || !tools.is_empty() {
            return ("…".to_owned(), None);
        }
        let gray = tool_uses::listed_gray(world, tool.id, language);
        let denial = gray.filter(|_| !tool.enabled);
        return (tool.cells.into_iter().nth(1).unwrap_or_default(), denial);
    }
    match (own.as_slice(), gear) {
        ([], None) if consumed_use(world, id).is_some() => {
            let mut uses = consumed_use(world, id)
                .into_iter()
                .flat_map(|uses| uses.values());
            let only = uses.next().filter(|_| uses.next().is_none());
            let action = only.map_or("…".to_owned(), |action| consumed_label(language, action));
            (action, None)
        }
        ([], None) => {
            let (ko, en) = if world.robot_deployment(id).is_some() {
                ("로봇 배치", "Deploy robot")
            } else if world.can_prepare_gas_mask(id) {
                ("필터 준비", "Prepare filter")
            } else {
                ("개 호루라기 불기", "Blow dog whistle")
            };
            (language.text(ko, en).to_owned(), None)
        }
        ([], Some(row)) => {
            let entry = super::gear::entries(game, language)
                .into_iter()
                .find(|entry| entry.id == row);
            let label = entry.and_then(|entry| entry.cells.into_iter().nth(1));
            (label.unwrap_or_default(), None)
        }
        ([only], None) => {
            let gray = listed_gray(only).then(|| refusal(language, world, only));
            (label(language, only.label), gray.flatten())
        }
        _ => ("…".to_owned(), None),
    }
}

/// Both selectors share use previews and the extra actions of the chosen tool.
fn main_list(game: &Session, menu: &PanelMenu, language: Language, uses: &[ItemUse]) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let gear = super::gear::entries(game, language);
    let tools = tool_uses::rows(world, language);
    let title = if uses.is_empty() && gear.is_empty() && tools.is_empty() {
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
            let action = if it.action.action == "MOLOTOV_LIT" {
                tr("몸에 부딪쳐 깨기", "Smash on yourself").to_owned()
            } else {
                label(language, it.label)
            };
            let title = if it.item == 0 {
                tr("내장 공구", "Integrated toolset")
            } else {
                name(language, world, it.kind)
            };
            let mut shown = title.to_owned();
            if let Some(inside) = world.carried_creature(it.item) {
                shown = format!("{shown} ({})", language.creature_name(world, inside));
            }
            let cells = [shown, action.clone(), state];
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
    list.rows.extend(tools);
    list.rows.extend(gear);
    if let Some(title) = question(world, menu, language) {
        list.title = title;
    }
    list.direction = game.choosing_use_square();
    list.action('.', tr("사용", "Use"));
    // The keys of the parts that the chosen remedy can treat.
    let chosen = match menu.row {
        Some(id) => uses.iter().find(|it| row(it) == Some(id)),
        None => uses.first(),
    };
    if let Some(it) = chosen.filter(|it| it.denial.is_none()) {
        let parts = world.remedy_parts(&it.action.rule);
        for (key, part) in treatment_choices() {
            if parts.contains(&part) {
                list.action(key, language.body_part(part));
            }
        }
    }
    gadget_uses::decorate(world, uses, chosen, &mut list, language);
    list
}

/// The change of the item that the action itself makes.
fn change(rule: &UseRule) -> Option<&Transform> {
    match rule {
        UseRule::Transform(rule) => Some(rule),
        UseRule::DelayedTransform(rule) => Some(&rule.change),
        UseRule::SetTransform(set) => Some(&set.change),
        UseRule::SetTransformed(set) => Some(&set.change),
        UseRule::Drug(_) | UseRule::Practice(_) | UseRule::Instrument(_) => None,
        UseRule::Heal(_) | UseRule::Cauterize(_) => None,
        UseRule::Unpack(_) | UseRule::AmmoBelt(_) | UseRule::RevealMap(_) => None,
        UseRule::FireweaponOff(_) | UseRule::FireweaponOn(_) => None,
        UseRule::ManualNoise(_) | UseRule::PassiveNoise(_) | UseRule::ChangeScent(_) => None,
        UseRule::DeployFurn { .. } | UseRule::DeployTent(_) | UseRule::PlaceNpc(_) => None,
        UseRule::Bomb(_) => None,
        UseRule::Firestarter(_)
        | UseRule::PocketDimension(_)
        | UseRule::CastSpell(_)
        | UseRule::Multicooker { .. }
        | UseRule::ConfigurePaint { .. }
        | UseRule::Untyped
        | UseRule::Invalid(_) => None,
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

/// What a use with a call of its own would do.
fn care_preview(language: Language, world: &World, it: &ItemUse) -> Option<String> {
    let tr = |ko: &str, en: &str| language.text(ko, en).to_owned();
    if it.slot >= CAMERA_WIPE_SLOT {
        let photos = world.camera_photos(it.item).len();
        return Some(tr(
            &format!("사진 {photos}장을 지웁니다."),
            &format!("Erase {photos} photographs."),
        ));
    }
    Some(match it.action.action.as_str() {
        "BLOOD_DRAW" if world.blood_corpse().is_some() => tr(
            "여기 시체나 자신의 피를 뽑습니다.",
            "Draw from the corpse here or yourself.",
        ),
        "BLOOD_DRAW" => tr(
            "자신의 피를 뽑습니다. 갈증과 고통.",
            "Draw your own blood: thirst and pain.",
        ),
        "PETFOOD" => tr("먹일 옆 사람을 고르세요.", "Choose the person to feed."),
        "TOWEL" => tr("몸을 닦거나 말립니다.", "Wipe or dry yourself."),
        "DIVE_TANK" if world.tool_running(it.item) => tr("끄고 뗍니다.", "Turn it off."),
        "DIVE_TANK" => tr(
            "물속에서 숨을 쉽니다. 1분에 충전 1.",
            "Breathe under water: 1 charge a minute.",
        ),
        "OXYGEN_BOTTLE" => {
            let left = world.tool_charges(it.item).unwrap_or(0);
            tr(
                &format!("10초. 연기와 천식을 덜어 줍니다. 충전 {left}."),
                &format!("10 s. Clears smoke and asthma. {left} left."),
            )
        }
        _ => return None,
    })
}

/// The result, its time and its price, before the player decides.
fn preview(language: Language, world: &World, it: &ItemUse) -> String {
    let tr = |ko, en| language.text(ko, en);
    if it.action.action == "TOGGLE_UPS_CHARGING" {
        return if world.ups_charging_enabled(it.item) {
            tr(
                "UPS 충전 중입니다. 고르면 끕니다.",
                "Charges from a UPS. Turns it off.",
            )
        } else {
            tr("고르면 UPS로 충전합니다.", "Will charge from a UPS.")
        }
        .to_owned();
    }
    if let Some(text) = care_preview(language, world, it) {
        return text;
    }
    if it.action.action == "CAPTURE_MONSTER_ACT" {
        return carrier_preview(language, world, it.item);
    }
    if it.action.action == "FISH_ROD" {
        if let Ok((_, _, words)) = world.fishing_rod_spot() {
            return format!(
                "{}   {}",
                language.text(&words.ko, &words.en),
                tr("최대 5시간", "up to 5h")
            );
        }
        return String::new();
    }
    if world.incendiaries_enabled() {
        match it.action.action.as_str() {
            "MOLOTOV_LIT" => {
                return tr(
                    "자신과 주변 8칸에 불이 붙습니다.",
                    "Fire on you and the 8 squares around.",
                )
                .to_owned();
            }
            "FIRECRACKER" => return tr("3초 뒤 펑", "Bang in 3s").to_owned(),
            "FIRECRACKER_PACK" => return tr("3초 뒤 26발", "26 bangs from 3s on").to_owned(),
            _ => {}
        }
        if let Some(rule) = change(&it.action.rule) {
            if let Some(kind) = world.map().catalog().item_kind(&rule.target) {
                if world.map().catalog().thrown_tool(kind) == Some(crt_core::ThrownTool::Incendiary)
                {
                    return tr("6초 뒤 폭발", "Goes off in 6s").to_owned();
                }
            }
        }
    }
    if let Some(text) = super::bombs::preview(language, world, it) {
        return text;
    }
    let part = world
        .remedy_choice(&it.action.rule)
        .map(|part| language.body_part(part));
    let rule = match &it.action.rule {
        UseRule::Heal(rule) => {
            let level = world.skill("firstaid");
            let mut parts = vec![part.unwrap_or_default().to_owned()];
            if rule.bleed.ppm > 0 {
                parts.push(format!(
                    "{} {}%",
                    tr("지혈", "Stop bleed"),
                    rule.bleed.ppm / 10_000
                ));
            }
            for (label, power) in [
                (tr("붕대", "Bandage"), rule.bandage.at(level)),
                (tr("소독", "Disinfect"), rule.disinfect.at(level)),
            ] {
                if power > 0 {
                    parts.push(format!("{label} {}", strength(language, power)));
                }
            }
            return parts.join("   ");
        }
        UseRule::Cauterize(_) => {
            return format!(
                "{}   {}",
                part.unwrap_or_default(),
                tr("상처를 지집니다. 아픕니다.", "Burns the wound. It hurts.")
            );
        }
        UseRule::Drug(_) => {
            if let Some(dose) = world.dose_preview(it.item) {
                let (mut parts, warnings) = super::needs::dose_preview_parts(language, &dose);
                if dose.moves > 0 {
                    parts.push(format!(
                        "{} {}{}",
                        tr("시간", "time"),
                        seconds(world.elapsed_cost(dose.moves).into()),
                        tr("초", "s")
                    ));
                }
                parts.extend(warnings);
                return parts.join(" · ");
            }
            return String::new();
        }
        UseRule::Untyped
            if matches!(
                it.action.action.as_str(),
                "INHALER" | "STIMPACK" | "JET_INJECTOR"
            ) =>
        {
            if let Some(dose) = world.dose_preview(it.item) {
                let (parts, warnings) = super::needs::dose_preview_parts(language, &dose);
                let mut all = parts;
                all.extend(warnings);
                return all.join(" · ");
            }
            return String::new();
        }
        rule => match change(rule) {
            Some(rule) => rule,
            None => return String::new(),
        },
    };
    let target = world.map().catalog().item_kind(&rule.target);
    let target = target.map_or(rule.target.as_str(), |kind| name(language, world, kind));
    let mut parts = vec![format!("{} → {target}", name(language, world, it.kind))];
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

/// The squares of a carrier: the direction, the species and the chance.
fn carrier_preview(language: Language, world: &World, item: u64) -> String {
    let tr = |ko, en| language.text(ko, en);
    let targets = world.carrier_targets(item).unwrap_or_default();
    if let Some(inside) = world.carried_creature(item) {
        let name = language.creature_name(world, inside);
        return language
            .text(
                &format!("{name} · 놓을 방향 선택"),
                &format!("Choose where to place the {name}"),
            )
            .to_owned();
    }
    let player = world.player();
    let directions = language.direction_commands();
    let parts: Vec<_> = targets
        .iter()
        .map(|target| {
            let found = directions
                .iter()
                .find(|(d, _)| player.neighbor(*d) == Some(target.at));
            let way = found.map_or("", |&(_, name)| name);
            let chance = target
                .one_in
                .map_or_else(|| tr("확실", "certain").to_owned(), |n| format!("1/{n}"));
            let creature = language.species_name(&target.creature);
            format!("{way} {creature} {chance}")
        })
        .collect();
    parts.join("   ")
}

/// Why a carrier cannot act, with the species where BN names it.
fn carrier_reason(language: Language, world: &World, it: &ItemUse, why: CarrierDenial) -> String {
    let item = name(language, world, it.kind);
    let inside = world.carried_creature(it.item);
    // The creature that gave this answer, if it is still to be caught.
    let near = world.monsters().iter().find(|m| {
        world.can_see_monster(m) && world.carrier_refusal(it.item, m.position) == Some(why)
    });
    let creature = inside
        .or(near)
        .map_or("", |m| language.creature_name(world, m));
    let (ko, en) = match why {
        CarrierDenial::Mounted => (
            "탄 채로는 가둘 수 없습니다.".to_owned(),
            "You cannot capture a creature mounted.".to_owned(),
        ),
        CarrierDenial::NoCreature => (
            "근처에 가둘 동물이 없습니다.".to_owned(),
            "There is no creature nearby you can capture.".to_owned(),
        ),
        CarrierDenial::TooBig => (
            "너무 커서 들어가지 않습니다.".to_owned(),
            format!("The {creature} is too big to put in your {item}."),
        ),
        CarrierDenial::Bound => (
            "의뢰나 장치에 묶여 있어 가둘 수 없습니다.".to_owned(),
            "It belongs to a job or a device.".to_owned(),
        ),
        CarrierDenial::TwoHanded => (
            "방패를 든 채로는 너무 무겁습니다.".to_owned(),
            "Too heavy to hold with a shield.".to_owned(),
        ),
        CarrierDenial::Conjured => (
            "마법으로 만든 물품에는 가둘 수 없습니다.".to_owned(),
            "A conjured item cannot hold it.".to_owned(),
        ),
        CarrierDenial::NoRoom => (
            "놓을 자리가 없습니다.".to_owned(),
            format!("There is no place to put the {creature}."),
        ),
        CarrierDenial::QuestCage => (
            "의뢰 고양이입니다. 의뢰 명령으로 놓아주세요.".to_owned(),
            "Use the job command for this cat.".to_owned(),
        ),
    };
    language.text(&ko, &en).to_owned()
}

/// BN's own message in English, and the same in Korean.
pub(crate) fn carried(world: &World, report: &CarrierReport) -> Message {
    let [ko_creature, creature] = said_languages().map(|l| l.species_name(&report.creature));
    let kind = world.instance(report.item).map(|it| it.kind);
    let ko_item = kind.map_or("", |kind| name(Language::Ko, world, kind));
    let en_item = kind.map_or("", |kind| name(Language::En, world, kind));
    let (tone, korean, english) = match report.outcome {
        CarrierOutcome::Caught => (
            Tone::Good,
            format!("{ko_creature}을(를) {ko_item}에 가뒀습니다."),
            format!("You capture the {creature} in your {en_item}."),
        ),
        CarrierOutcome::Escaped => (
            Tone::Warn,
            format!("{ko_creature}이(가) {ko_item}을(를) 피했습니다."),
            format!("The {creature} avoids your attempts to put it in the {en_item}."),
        ),
        CarrierOutcome::Released => (
            Tone::Good,
            format!("{ko_creature}을(를) 놓아주었습니다."),
            format!("You release the {creature}."),
        ),
    };
    Message::new(tone, &korean, &english)
}

/// Message shown after a directional combat tool use (`TAZER`, `TAZER2`, `EXTINGUISHER`).
pub(crate) fn combat_tool_done(world: &World, report: &CombatToolReport) -> Message {
    let ko_item = name(Language::Ko, world, report.before);
    let en_item = name(Language::En, world, report.before);
    let (tone, korean, english) = match report.outcome {
        CombatToolOutcome::Shocked { damage } => (
            Tone::Good,
            format!("{ko_item}로 {damage}의 전기 피해를 입혔습니다."),
            format!("You shock the target with your {en_item} for {damage} damage."),
        ),
        CombatToolOutcome::Dodged => (
            Tone::Warn,
            format!("상대가 {ko_item}을(를) 피했습니다."),
            format!("The target dodges your {en_item}."),
        ),
        CombatToolOutcome::Extinguished {
            reduced, blinded, ..
        } => {
            if reduced > 0 {
                (
                    Tone::Good,
                    format!("{ko_item}로 불길을 줄였습니다."),
                    format!("You spray foam from your {en_item} and dampen the fire."),
                )
            } else if blinded {
                (
                    Tone::Good,
                    format!("{ko_item}로 대상의 눈을 가렸습니다."),
                    format!("Foam from your {en_item} blinds the target."),
                )
            } else {
                (
                    Tone::Plain,
                    format!("{ko_item}을(를) 분사했습니다."),
                    format!("You spray foam from your {en_item}."),
                )
            }
        }
    };
    Message::new(tone, &korean, &english)
}

fn reason(language: Language, world: &World, it: &ItemUse, denial: &UseDenial) -> String {
    let item = name(language, world, it.kind);
    let rule = change(&it.action.rule);
    let own = |text: Option<&String>, usual: &str| {
        let raw = text.map_or(usual, |t| t.as_str());
        let localized = language.translate_inline_owned(raw, None, None, None);
        filled(&localized, item)
    };
    let (ko, en) = match denial {
        UseDenial::Carrier(why) => return carrier_reason(language, world, it, *why),
        UseDenial::NotWorn => (
            "먼저 착용해야 합니다.".to_owned(),
            format!("You need to wear the {item} before activating it."),
        ),
        UseDenial::TooWet => (
            format!("{item}: 너무 젖어 더 닦을 수 없습니다."),
            format!("That {item} is too wet to soak up any more liquid!"),
        ),
        UseDenial::Full => (
            format!("{item}이(가) 가득 차 있습니다!"),
            format!("That {item} is full!"),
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
            "불씨가 필요합니다!".to_owned(),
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
            let data = world.map().catalog();
            let names = |lang: Language| {
                let name = |(id, level): &(String, i16)| {
                    let known = QUALITIES.iter().find(|q| q.0 == id.as_str());
                    let text = match known {
                        Some(q) => lang
                            .lookup_inline(q.2, None, None)
                            .unwrap_or_else(|| lang.text(q.1, q.2)),
                        None => lang.named(data, crt_core::Named::Quality, id),
                    };
                    format!("{text} {level}")
                };
                missing.iter().map(name).collect::<Vec<_>>().join(", ")
            };
            (
                format!("가까이에 도구가 필요합니다: {}", names(language)),
                format!("You need a tool with {}.", names(language)),
            )
        }
        UseDenial::MissingItems(missing) => {
            let names = missing
                .iter()
                .map(|id| {
                    let kind = world.map().catalog().item_kind(id);
                    kind.map_or(id.as_str(), |kind| said_name(language, world, kind))
                })
                .collect::<Vec<_>>()
                .join(", ");
            (
                format!("가지고 있어야 합니다: {names}"),
                format!("You need to carry: {names}."),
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
        UseDenial::Ticking => {
            let actor = match &it.action.rule {
                UseRule::Bomb(actor) => actor.lit_message.as_ref(),
                _ => None,
            };
            let usual = "You've already set the %s's timer you might want to get away from it.";
            (super::bombs::ticking(world, it), own(actor, usual))
        }
        UseDenial::VisionFine => (
            "시력은 이미 괜찮습니다.".to_owned(),
            "Your vision is fine already.".to_owned(),
        ),
        UseDenial::Conjured => (
            "마법으로 만든 물품은 바꿀 수 없습니다.".to_owned(),
            "A conjured item cannot change.".to_owned(),
        ),
        UseDenial::Mounted => (
            "타고 있는 동안에는 할 수 없습니다.".to_owned(),
            "You cannot do that while mounted.".to_owned(),
        ),
        UseDenial::NoWound => (
            "출혈이나 물린 상처가 없습니다.".to_owned(),
            "You are not bleeding or bitten.".to_owned(),
        ),
        UseDenial::NoPartHelped => (
            "이 물품이 도움이 될 부위가 없습니다.".to_owned(),
            "No limb would benefit from it.".to_owned(),
        ),
        UseDenial::Underground => (
            "지상에 올라가서 읽으세요.".to_owned(),
            format!("You should read your {item} when you get to the surface."),
        ),
        UseDenial::TooDark => (
            "너무 어두워 읽을 수 없습니다.".to_owned(),
            "It's too dark to read.".to_owned(),
        ),
        UseDenial::NothingNew => (
            format!("{item}에는 새로운 것이 없습니다."),
            format!("There isn't anything new on the {item}."),
        ),
        UseDenial::NotReady(seconds) => (
            format!("{seconds}초 남았습니다."),
            format!("{seconds} s remaining."),
        ),
        UseDenial::Incompatible => (
            "이 몸에는 맞지 않는 치료품입니다.".to_owned(),
            "It does not work on your body.".to_owned(),
        ),
        UseDenial::Dose(denial) => {
            return super::needs::dose_denial_words(language, world, it.kind, *denial);
        }
        UseDenial::NoCableSystem => (
            "연결할 케이블 충전 장치가 없어 그대로 둡니다.".to_owned(),
            "You have no cable charging system to plug it in, so you leave it alone.".to_owned(),
        ),
        UseDenial::SecondSolarArray => (
            "같은 종류를 이미 펼쳐 놓았습니다.".to_owned(),
            format!("You cannot use the {item} with another of it's kind."),
        ),
        UseDenial::StillWorn => (
            "벗은 다음에 꾸릴 수 있습니다.".to_owned(),
            format!("You can't pack your {item} until you take it off."),
        ),
        UseDenial::CannotDismantle => (
            "지금은 풀 수 없습니다.".to_owned(),
            "You cannot take it apart now.".to_owned(),
        ),
        UseDenial::NothingHere => (
            format!("{item}(을)를 여기에서 쓸만한 용도가 떠오르지 않습니다."),
            format!("There's nothing to use the {item} on here."),
        ),
        UseDenial::KnownStyle => (
            "이미 익힌 무술입니다.".to_owned(),
            "You already know this style.".to_owned(),
        ),
        UseDenial::NotSterile => (
            "멸균되지 않은 CBM은 이식할 수 없습니다.".to_owned(),
            "This CBM is not sterile, you can't install it.".to_owned(),
        ),
        UseDenial::NoImplant => (
            "이 바이오닉은 이식할 수 없습니다.".to_owned(),
            "You can't install this bionic.".to_owned(),
        ),
        UseDenial::Fishing(why) => match why {
            FishingDenial::Mounted => (
                "탈것에서 내린 뒤에 낚시할 수 있습니다.".to_owned(),
                "You can't fish while mounted.".to_owned(),
            ),
            FishingDenial::Blind => (
                "앞이 보이지 않아 낚시할 수 없습니다.".to_owned(),
                "You cannot fish while you are blind.".to_owned(),
            ),
            FishingDenial::NoWater => (
                "여기서는 낚시할 수 없습니다.".to_owned(),
                "You can't fish there!".to_owned(),
            ),
            FishingDenial::TooSmall => (
                "물이 너무 좁아 아무것도 잡히지 않을 것입니다.".to_owned(),
                "You doubt you will catch anything here, best look elsewhere.".to_owned(),
            ),
        },
    };
    language.text(&ko, &en).to_owned()
}

/// Localized warning when a carried remedy cannot be applied from `F` or `;`.
pub(crate) fn remedy_denial_message(world: &World, kind: Item, denial: &UseDenial) -> Message {
    let words = |language: Language| {
        let item = name(language, world, kind);
        let (ko, en) = match denial {
            UseDenial::NoPartHelped => (
                "이 물품이 도움이 될 부위가 없습니다.".to_owned(),
                "No limb would benefit from it.".to_owned(),
            ),
            UseDenial::Underwater => (
                "물속에서는 사용할 수 없습니다.".to_owned(),
                "This item cannot be used while underwater.".to_owned(),
            ),
            UseDenial::Mounted => (
                "타고 있는 동안에는 할 수 없습니다.".to_owned(),
                "You cannot do that while mounted.".to_owned(),
            ),
            UseDenial::Incompatible => (
                "이 몸에는 맞지 않는 치료품입니다.".to_owned(),
                "It does not work on your body.".to_owned(),
            ),
            UseDenial::NeedsCharges(n) => (
                format!("충전량이 {n} 이상 필요합니다."),
                format!(
                    "Needs at least {n} charge{}.",
                    if *n == 1 { "" } else { "s" }
                ),
            ),
            _ => (
                format!("{item}: 지금은 사용할 수 없습니다."),
                format!("Cannot use the {item} right now."),
            ),
        };
        language.text(&ko, &en).to_owned()
    };
    Message::new(Tone::Warn, &words(Language::Ko), &words(Language::En))
}

/// BN's own message in English, and what happened in Korean.
/// What the toggle of the use menu did, with BN's words.
pub(crate) fn ups_toggled(world: &World, item: Item, on: bool) -> Message {
    let ko_item = name(Language::Ko, world, item);
    let en_item = name(Language::En, world, item);
    if on {
        Message::new(
            Tone::Good,
            &format!("{ko_item}: 가진 UPS로 충전합니다."),
            &format!("You will recharge the {en_item} using any available Unified Power System."),
        )
    } else {
        Message::new(
            Tone::Good,
            &format!("{ko_item}: UPS 충전을 끕니다."),
            &format!("You will no longer recharge the {en_item} via UPS."),
        )
    }
}

pub(crate) fn heating_toggled(world: &World, item: Item, on: bool) -> Message {
    let ko = name(Language::Ko, world, item);
    let en = name(Language::En, world, item);
    let [ko, en] = if on {
        [
            format!("이제 따뜻하게 먹으면 더 맛있는 음식을 먹을 때 {ko}(을)를 사용해 데웁니다."),
            format!("You will try to use {en} to heat food next time you eat something that should be eaten hot."),
        ]
    } else {
        [
            format!("이제 {ko}(을)를 음식을 데우는데 쓰지 않습니다."),
            format!("You will no longer use {en} to heat food."),
        ]
    };
    Message::new(Tone::Good, &ko, &en)
}

/// Resolve the original action even after the item is changed or gone.
/// A mod may give two actions with the same msgid different contexts.
pub(crate) fn transform_translation(
    world: &World,
    language: Language,
    item: &str,
    action: &str,
) -> Option<String> {
    let data = world.map().catalog();
    let def = data.item_definition(item)?;
    let rule = change(&def.uses.get(action)?.rule)?;
    let text = rule.message.as_deref()?;
    let key = crate::translate::Text {
        one: text,
        context: rule.message_context.as_deref(),
    };
    let translated = crate::translate::strip_markup(language.find(&key, None)?);
    if translated.trim().is_empty() || translated.contains(super::screen::unprintable) {
        return None;
    }
    Some(filled(&translated, language.item_name(def)))
}

pub(crate) fn done(world: &World, report: UseReport, action: &UseAction) -> Message {
    if let Some(care) = report.care {
        return remedy(care);
    }
    if matches!(action.rule, UseRule::Drug(_))
        || matches!(action.action.as_str(), "ARTIFACT" | "INHALER" | "STIMPACK")
        || world
            .dose_notes()
            .iter()
            .any(|n| matches!(n, crt_core::DoseNote::Use(_)))
    {
        let ko_item = name(Language::Ko, world, report.before);
        let en_item = name(Language::En, world, report.before);
        let mut ko = Vec::new();
        let mut en = Vec::new();
        // A vitamin message comes besides the words of the drug.
        if world
            .dose_notes()
            .iter()
            .any(|n| !matches!(n, crt_core::DoseNote::Vitamin(_)))
        {
            for &note in world.dose_notes() {
                ko.push(super::needs::dose_note_words(Language::Ko, world, note));
                en.push(super::needs::dose_note_words(Language::En, world, note));
            }
        } else {
            let eng = match &action.rule {
                UseRule::Drug(drug) => drug
                    .message
                    .as_deref()
                    .map(|t| filled(t, en_item))
                    .unwrap_or_else(|| format!("You use your {en_item}.")),
                _ if action.action == "ARTIFACT" => format!("You activate the {en_item}."),
                _ if action.action == "STIMPACK" => {
                    "You inject yourself with the stimulants.".to_owned()
                }
                _ => format!("You use your {en_item}."),
            };
            ko.push(if action.action == "ARTIFACT" {
                format!("{ko_item}: 발동했습니다.")
            } else {
                format!("{ko_item}: 복용했습니다.")
            });
            en.push(eng);
            for &note in world.dose_notes() {
                ko.push(super::needs::dose_note_words(Language::Ko, world, note));
                en.push(super::needs::dose_note_words(Language::En, world, note));
            }
        }
        let tone = dose_tone(world.dose_notes());
        return Message::new(tone, &ko.join(" "), &en.join(" "));
    }
    match action.action.as_str() {
        "FIRECRACKER" => {
            return Message::new(
                Tone::Good,
                "폭죽에 불을 붙입니다.",
                "You light the firecracker.",
            );
        }
        "FIRECRACKER_PACK" => {
            return Message::new(
                Tone::Good,
                "폭죽 다발에 불을 붙입니다.",
                "You light the pack of firecrackers.",
            );
        }
        "MOLOTOV_LIT" => {
            return Message::new(
                Tone::Good,
                "화염병을 자신에게 깨뜨렸습니다.",
                "You smash the Molotov cocktail on yourself.",
            );
        }
        _ => {}
    }
    if let UseRule::RevealMap(map) = &action.rule {
        return Message::new(Tone::Good, map_read(&map.message), &map.message);
    }
    if let Some(rule) = change(&action.rule) {
        if let Some(text) = rule.message.as_deref() {
            // Save the two static fallbacks. The reader can supply a mod catalog later.
            let [ko, en] = said_languages();
            let korean = match rule.message_context {
                None => bn_message(text).unwrap_or(text),
                Some(_) => text,
            };
            let mut message = Message::new(
                Tone::Good,
                &filled(korean, ko.item_name_of(world, report.before)),
                &filled(text, en.item_name_of(world, report.before)),
            );
            if let Some(def) = world.item_definition(report.before) {
                if let Some((key, _)) = def
                    .uses
                    .iter()
                    .find(|(_, used)| std::ptr::eq(*used, action))
                {
                    message = message.for_transform(&def.id, key);
                }
            }
            return message;
        }
    }
    let (ko_before, ko_after) = (
        said_name(Language::Ko, world, report.before),
        said_name(Language::Ko, world, report.after),
    );
    let (en_before, en_after) = (
        name(Language::En, world, report.before),
        name(Language::En, world, report.after),
    );
    if action.action == "CONTACTS" {
        let korean = format!("{ko_before}: 눈에 끼웠습니다.");
        let english = format!("You put the {en_before} in your eyes.");
        return Message::new(Tone::Good, &korean, &english);
    }
    if matches!(action.rule, UseRule::Unpack(_)) {
        let korean = format!("{ko_before}(을)를 풀어 내용물을 발밑에 내려놓았습니다.");
        let english = format!("You unpack the {en_before} and drop its contents on the ground.");
        return Message::new(Tone::Good, &korean, &english);
    }
    let english = format!("{en_before} → {en_after}");
    let korean = match action.label.as_deref() {
        Some(text) => format!("{}: {ko_before} → {ko_after}", label(Language::Ko, text)),
        None => format!("{ko_before} → {ko_after}"),
    };
    Message::new(Tone::Good, &korean, &english)
}

/// The messages of BN's maps in Korean. A map of a mod has the plain sentence.
fn map_read(message: &str) -> &'static str {
    const KOREAN: &[(&str, &str)] = &[
        (
            "You add the hidden stations to your map",
            "숨겨진 역들을 지도에 더했습니다.",
        ),
        (
            "You add the regional transportation systems to your map.",
            "지도에 지역 교통 체계를 추가했습니다.",
        ),
        (
            "You add roads and facilities to your map.",
            "지도에 도로와 시설물이 있는 지점을 추가했습니다.",
        ),
        (
            "You add roads and possible supply points to your map.",
            "지도에 도로와 보급장소를 추가했습니다.",
        ),
        (
            "You add roads and points of interest to your map.",
            "지도에 도로와 관심지점을 추가했습니다.",
        ),
        (
            "You add subway lines and underground stations to your map.",
            "지하철 선로와 지하 역을 지도에 기록했습니다.",
        ),
        (
            "You add the local sewer systems to your map.",
            "지도에 지역 하수도 구조를 추가했습니다.",
        ),
        (
            "You mark potential entry points and underground routes in the margins of your map.",
            "지도 곳곳에 잠재적 출입구 및 지하 통로를 기록했습니다.",
        ),
        (
            "You add trails and trailheads to your map.",
            "지도에 산길과 기점을 추가했습니다.",
        ),
        (
            "You add roads and tourist attractions to your map.",
            "지도에 도로와 관광 명소를 추가했습니다.",
        ),
        (
            "You add roads and restaurants to your map.",
            "지도에 도로와 식당을 추가했습니다.",
        ),
        (
            "You add local waterways and notable features on the shore to your map.",
            "지도에 지역 수로와 해안의 주목할 만한 지형을 추가했습니다.",
        ),
        (
            "You add roads and abandoned buildings to your map.",
            "지도에 도로와 버려진 건물을 추가했습니다.",
        ),
        (
            "You add terrain and roads to your map.",
            "지도에 지형과 도로를 추가했습니다.",
        ),
        (
            "You add refugee centers, evac shelters, and connecting roads to your map.",
            "피난시설, 비상 대피소, 연결 도로를 지도에 추가합니다.",
        ),
    ];
    let known = KOREAN.iter().find(|row| row.0 == message);
    known.map_or("새 지역을 지도에 표시했습니다.", |row| row.1)
}

/// What a remedy did to the body part.
fn remedy(care: CareReport) -> Message {
    let (ko_part, en_part) = (
        Language::Ko.body_part(care.part),
        Language::En.body_part(care.part),
    );
    let mut news: Vec<(String, String)> = Vec::new();
    let mut say = |ko: String, en: String| news.push((ko, en));
    if care.cauterized && care.painless {
        say(
            "상처를 지졌습니다. 조금 가렵습니다.".into(),
            "You cauterize yourself. It itches a little.".into(),
        );
    } else if care.cauterized {
        say(
            "상처를 지졌습니다. 몹시 아픕니다!".into(),
            "You cauterize yourself. It hurts like hell!".into(),
        );
    } else {
        match care.bleed {
            Some(true) => say("출혈을 멈췄습니다.".into(), "You stop the bleeding.".into()),
            Some(false) => say(
                "출혈이 멈추지 않습니다.".into(),
                "The bleeding goes on.".into(),
            ),
            None => {}
        }
        if care.bite == Some(true) {
            say(
                "물린 상처를 씻었습니다.".into(),
                "You clean the bite.".into(),
            );
        }
        if care.infection == Some(true) {
            say(
                "감염을 치료했습니다.".into(),
                "You cure the infection.".into(),
            );
        }
        if care.bandage > 0 {
            say(
                format!("{ko_part}에 붕대를 감았습니다."),
                format!("You bandage your {en_part}."),
            );
        }
        if care.disinfect > 0 {
            say(
                format!("{ko_part} 상처를 소독했습니다."),
                format!("You disinfect your {en_part}."),
            );
        }
    }
    // A failed roll is news too.
    if care.bite == Some(false) {
        news.push((
            "상처가 여전히 쑤십니다.".into(),
            "Your wound still aches.".into(),
        ));
    }
    if care.infection == Some(false) {
        news.push((
            "상처가 여전히 아픕니다.".into(),
            "Your wound still hurts.".into(),
        ));
    }
    if news.is_empty() {
        news.push((
            format!("{ko_part}을(를) 치료했습니다."),
            format!("You treat your {en_part}."),
        ));
    }
    let (ko, en): (Vec<_>, Vec<_>) = news.into_iter().unzip();
    let failed = [care.bleed, care.bite, care.infection].contains(&Some(false));
    let tone = if failed { Tone::Warn } else { Tone::Good };
    Message::new(tone, &ko.join(" "), &en.join(" "))
}

/// The tone of drug and vitamin notices: deficiency and excess warn.
fn dose_tone(notes: &[crt_core::DoseNote]) -> Tone {
    use crt_core::{DoseNote, VitaminNote::*};
    let bad = |n: &DoseNote| matches!(n, DoseNote::Use(note) if note.bad());
    if notes.iter().any(|n| {
        bad(n)
            || matches!(
                n,
                DoseNote::TooMuch
                    | DoseNote::Hollow
                    | DoseNote::Shakes
                    | DoseNote::Dread
                    | DoseNote::Vitamin(
                        BrittleBones | Tired | Blurred | SlowHealing | Scurvy | Unstable | Weird
                    )
            )
    }) {
        Tone::Warn
    } else {
        Tone::Good
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crt_core::BodyPart;

    /// What: the news of a remedy says when a roll failed and when a burn gave
    /// no pain. Why: a failed bite roll must not read as a success. How: word a
    /// report of each kind.
    #[test]
    fn a_failed_roll_and_a_painless_burn_are_told() {
        let mut care = CareReport {
            part: BodyPart::ArmL,
            gained: 0,
            bleed: None,
            bite: Some(false),
            infection: None,
            bandage: 0,
            disinfect: 0,
            cauterized: false,
            painless: false,
        };
        let said = remedy(care);
        assert_eq!(said.tone(), Tone::Warn);
        assert_eq!(said.text(Language::En), "Your wound still aches.");
        (care.cauterized, care.painless) = (true, true);
        assert_eq!(
            remedy(care).text(Language::En),
            "You cauterize yourself. It itches a little. Your wound still aches."
        );
    }

    /// What: every `VitaminNote` renders in Korean and English, and warning
    /// deficiency/excess notes use `Tone::Warn` while recovery notes stay
    /// `Tone::Good`. Why: a deficiency warning must not look like good news.
    /// How: check `dose_note_words` on all 13 variants and `done` tone across
    /// a bad and a recovery note.
    #[test]
    fn vitamin_notes_word_both_languages_and_warn_on_bad_states() {
        use crt_core::{DoseNote, VitaminNote::*};
        let bad = [
            BrittleBones,
            Tired,
            Blurred,
            SlowHealing,
            Scurvy,
            Unstable,
            Weird,
        ];
        let good = [
            BonesRecovered,
            NotAnemic,
            SightReturned,
            Healing,
            ScurvyGone,
            Stable,
        ];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = crt_core::Catalog::load_for_mission(&root).unwrap();
        let spec: crt_core::MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["."],"fill_ter":"t_floor"})).unwrap();
        let world = World::new(spec.build(&data).unwrap(), crt_core::Point { x: 0, y: 0 }).unwrap();
        for note in bad.iter().chain(&good) {
            let ko = super::super::needs::dose_note_words(
                Language::Ko,
                &world,
                DoseNote::Vitamin(*note),
            );
            let en = super::super::needs::dose_note_words(
                Language::En,
                &world,
                DoseNote::Vitamin(*note),
            );
            assert!(!ko.is_empty() && !en.is_empty(), "{note:?}");
            assert_ne!(ko, en, "{note:?}");
        }
        for note in bad {
            assert_eq!(
                dose_tone(&[DoseNote::Vitamin(note)]),
                Tone::Warn,
                "{note:?}"
            );
        }
        for note in good {
            assert_eq!(
                dose_tone(&[DoseNote::Vitamin(note)]),
                Tone::Good,
                "{note:?}"
            );
        }
    }

    /// What: unpacking a package item (`UseRule::Unpack`) logs that its
    /// contents were unpacked onto the ground instead of `<item> → <item>`.
    /// Why: #453 reported `소형 구급상자 → 소형 구급상자`. How: call `done` on
    /// `1st_aid` and check both Korean and English messages.
    #[test]
    fn unpack_action_logs_contents_dropped_instead_of_arrow() {
        let data = crt_core::Catalog::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap();
        let spec: crt_core::MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["."],"fill_ter":"t_floor"})).unwrap();
        let world = World::new(spec.build(&data).unwrap(), crt_core::Point { x: 0, y: 0 }).unwrap();
        let kind = data.item_kind("1st_aid").unwrap();
        let action = data
            .item_definition("1st_aid")
            .unwrap()
            .uses
            .values()
            .find(|a| matches!(a.rule, UseRule::Unpack(_)))
            .unwrap();
        let report = UseReport {
            before: kind,
            after: kind,
            moves: 0,
            care: None,
        };
        let msg = done(&world, report, action);
        assert!(
            !msg.text(Language::En).contains('→'),
            "{}",
            msg.text(Language::En)
        );
        assert!(
            msg.text(Language::En).contains("unpack"),
            "{}",
            msg.text(Language::En)
        );
        assert!(
            !msg.text(Language::Ko).contains('→'),
            "{}",
            msg.text(Language::Ko)
        );
        assert!(
            msg.text(Language::Ko).contains("풀어 내용물을 발밑에"),
            "{}",
            msg.text(Language::Ko)
        );
    }

    /// What: the item-use menu translates `"Open pocket dimension"` into
    /// Korean (`"주머니 차원 열기"`) while keeping English unchanged.
    /// Why: #498 showed raw English next to `주머니 동굴 열쇠` in `--lang ko`.
    /// How: call `label` in both languages on the exact string from `uses.rs`.
    #[test]
    fn pocket_dimension_use_label_is_localized_in_korean() {
        assert_eq!(
            label(Language::Ko, "Open pocket dimension"),
            "주머니 차원 열기"
        );
        assert_eq!(
            label(Language::En, "Open pocket dimension"),
            "Open pocket dimension"
        );
    }
}
