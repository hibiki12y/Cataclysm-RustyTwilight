//! BN's Sort Armor list starts next to the skin. Only the visible part
//! changes when paging. Protection and encumbrance use the actual garment.
use crt_core::{BodySite, DamageType, Outcome, World};

use super::{layer_name, Language, ListPanel, PanelRow};

pub(crate) const HIDDEN: &str = "hide_armor_sprite";

pub(crate) fn hidden(world: &World, item: u64) -> bool {
    world
        .item_state(item)
        .is_some_and(|state| state.vars.contains_key(HIDDEN))
}

pub(crate) fn wearable(world: &World, id: u64) -> bool {
    world.instance(id).is_some_and(|it| {
        it.position.is_none()
            && !world.worn_armor_ids().any(|worn| worn == id)
            && world.armor_instance_profile(id).is_some()
            && matches!(world.dress_change(id), Outcome::Worn(_))
    })
}

/// Saved subpages above the body part and move selection.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub(crate) enum Dialog {
    Remove = 14,
    Side,
    Letters,
    Wear,
    WearHere,
    Help,
}

impl Dialog {
    pub(crate) fn read(key: u64) -> Option<Self> {
        use Dialog::*;
        [Remove, Side, Letters, Wear, WearHere, Help]
            .into_iter()
            .find(|&kind| kind as u64 == key)
    }

    pub(crate) fn question(self) -> bool {
        matches!(self, Self::Remove | Self::Side | Self::Letters)
    }
}

fn name(lang: Language, site: BodySite) -> &'static str {
    use BodySite::*;
    match site {
        Torso => lang.text("상체", "Torso"),
        Head => lang.text("머리", "Head"),
        Eyes => lang.text("눈", "Eyes"),
        Mouth => lang.text("입", "Mouth"),
        ArmL => lang.text("왼팔", "Left arm"),
        ArmR => lang.text("오른팔", "Right arm"),
        HandL => lang.text("왼손", "Left hand"),
        HandR => lang.text("오른손", "Right hand"),
        LegL => lang.text("왼다리", "Left leg"),
        LegR => lang.text("오른다리", "Right leg"),
        FootL => lang.text("왼발", "Left foot"),
        FootR => lang.text("오른발", "Right foot"),
    }
}

fn garment(world: &World, item: u64, owner: Option<u32>, lang: Language) -> Option<PanelRow> {
    let kind = if owner.is_some() {
        world.cargo_item(item)?.kind
    } else {
        world.instance(item)?.kind
    };
    let tr = |ko, en| lang.text(ko, en);
    let mut name = lang.item_name_of(world, kind).to_owned();
    if let Some(side) = super::super::names::worn_side_of(world, item, owner, lang) {
        name.push_str(side);
    }
    let Some(profile) = world.armor_instance_profile(item) else {
        // The companion's actual worn list can also contain ordinary clothing.
        return owner.map(|_| {
            let mut row = PanelRow::new(item, [name]);
            row.terms.push(world.item_id(kind).to_owned());
            row
        });
    };
    let letter = owner
        .is_none()
        .then(|| world.item_letter(item))
        .flatten()
        .map_or_else(String::new, |key| format!("[{key}] "));
    let mut row = PanelRow::new(
        item,
        [
            format!("{letter}{name}"),
            layer_name(lang, profile.layer).into(),
        ],
    );
    row.terms.push(world.item_id(kind).to_owned());
    let damage = match owner {
        Some(id) => world
            .companion_armor_damage(id, item)
            .or_else(|| world.companion_carried_armor_damage(id, item))?,
        None => world.armor_damage(item).unwrap_or(0),
    };
    row.detail = format!(
        "{} {}  ·  {} {}  ·  {} {}",
        tr("타격", "Bash"),
        profile.resistance(DamageType::Bash, damage),
        tr("절단", "Cut"),
        profile.resistance(DamageType::Cut, damage),
        tr("총탄", "Bullet"),
        profile.resistance(DamageType::Bullet, damage),
    );
    if let Some(stats) = world
        .armor_instance_stats(item)
        .or_else(|| world.armor_stats(kind))
    {
        row.detail.push_str(&format!(
            "  ·  {} {}%",
            tr("보호 범위", "Coverage"),
            stats.coverage
        ));
    }
    Some(row)
}

pub(crate) fn garments(
    world: &World,
    id: &'static str,
    site: Option<BodySite>,
    moving: Option<u64>,
    selected: Option<u64>,
    companion: Option<(u32, &[u64])>,
    lang: Language,
) -> ListPanel {
    let tr = |ko, en| lang.text(ko, en);
    let part = site.map_or(tr("전부", "All"), |part| name(lang, part));
    let owner = companion.map(|(npc, _)| npc);
    let mut title = format!(
        "{}  « {part} »  ·  {}",
        tr("보호구 정렬", "Sort Armor"),
        tr("안쪽부터", "Innermost first")
    );
    if let Some(npc) = owner.and_then(|id| world.npc(id)) {
        title = format!("{}  ·  {title}", lang.resident_name(world, &npc.name));
    }
    let mut list = ListPanel::new(id, title);
    let player;
    let order = if let Some((_, order)) = companion {
        order
    } else {
        player = world.armor_order();
        player.as_slice()
    };
    for &item in order {
        let cover = |part| match owner {
            Some(npc) => world.companion_armor_cover(npc, item, part),
            None => world.site_cover(item, part),
        };
        if site.is_some_and(|part| cover(part).is_none()) {
            continue;
        }
        let Some(mut row) = garment(world, item, owner, lang) else {
            continue;
        };
        if moving == Some(item) {
            row.cells.insert(0, tr("↕ 이동 중", "↕ Moving").into());
        }
        if owner.is_none() && hidden(world, item) {
            row.cells.push(tr("외형 숨김", "Hidden on sprite").into());
        }
        let parts = BodySite::ALL
            .into_iter()
            .filter_map(|part| {
                let enc = cover(part)?;
                let part_name = name(lang, part);
                Some(if owner.is_some() {
                    format!("{part_name} {enc}")
                } else {
                    format!("{part_name} {enc}/{}", world.site_encumbrance(part))
                })
            })
            .collect::<Vec<_>>();
        if !parts.is_empty() {
            row.detail.push_str(&format!(
                "  ·  {}  —  {}",
                if owner.is_some() {
                    tr("방해도", "Encumbrance")
                } else {
                    tr("부담도 (이 옷/전체)", "Encumbrance (item/total)")
                },
                parts.join("  ·  ")
            ));
        }
        list.rows.push(row);
    }
    list.empty = Some(tr("이 부위에 착용한 것이 없습니다.", "Nothing worn here.").into());
    let current = selected
        .filter(|&id| list.rows.iter().any(|row| row.id == id))
        .or_else(|| list.rows.first().map(|r| r.id));
    if owner.is_none() {
        super::window::fill(&mut list, world, site, current, lang);
    }
    if let Some(item) = current {
        if moving == Some(item) {
            list.action('.', tr("이동 마치기", "Stop moving"));
            list.action('i', tr("위로 이동", "Move up"));
            list.action('o', tr("아래로 이동", "Move down"));
        } else {
            list.action('.', tr("이동할 옷 선택", "Select to move"));
        }
        list.action('u', tr("벗기", "Remove"));
        if owner.is_none() {
            if world.shield_instance() == Some(item) {
                list.action('c', tr("착용 위치 변경", "Change side"));
            }
            list.action(
                'v',
                if hidden(world, item) {
                    tr("외형 표시", "Show on sprite")
                } else {
                    tr("외형 숨기기", "Hide on sprite")
                },
            );
            if world.item_letters_enabled() {
                list.action('a', tr("단축키 재배정", "Reassign letters"));
            }
        }
    }
    list.whole_action('b', tr("이전 부위", "Previous part"));
    list.whole_action('t', tr("다음 부위", "Next part"));
    list.whole_action('z', tr("기본 순서로 정렬", "Sort by layer"));
    list.whole_action('e', tr("착용", "Equip"));
    list.whole_action('f', tr("여기에 착용", "Equip here"));
    list.whole_action('g', tr("도움말", "Help"));
    list
}

pub(crate) fn dialog(
    world: &World,
    id: &'static str,
    dialog: Dialog,
    target: u64,
    companion: Option<u32>,
    lang: Language,
) -> ListPanel {
    let tr = |ko, en| lang.text(ko, en);
    let title = match dialog {
        Dialog::Remove => tr("선택한 장비를 착용해제 합니까?", "Remove selected armor?"),
        Dialog::Side => tr("착용하는 쪽을 바꿀까요?", "Swap side for this item?"),
        Dialog::Letters => tr(
            "보호구 단축키를 재설정 합니까?",
            "Reassign invlets for armor?",
        ),
        Dialog::Wear => tr("착용할 방어구", "Equip armor"),
        Dialog::WearHere => tr("이 위치에 착용할 방어구", "Equip armor here"),
        Dialog::Help => tr("방어구 정리 사용법", "Sort Armor help"),
    };
    let mut list = ListPanel::new(id, title);
    if let Some(npc) = companion.and_then(|owner| world.npc(owner)) {
        list.title = format!("{}  ·  {title}", lang.resident_name(world, &npc.name));
    }
    if dialog == Dialog::Help {
        let help = [
            ("↑ ↓", tr("옷 선택 또는 순서 변경", "Select or move armor")),
            ("← →", tr("신체 부위 전환", "Switch body part")),
            (
                "s / Enter",
                tr("이동 시작 또는 마치기", "Start or stop moving"),
            ),
            (
                "S",
                tr(
                    "안쪽에서 바깥쪽 순서로 정렬",
                    "Sort from innermost to outermost",
                ),
            ),
            ("u", tr("선택한 옷 벗기", "Remove selected armor")),
            ("e / E", tr("착용 / 현재 위치에 착용", "Equip / equip here")),
            ("c", tr("방패를 반대쪽에 착용", "Change shield side")),
            (
                "H",
                tr(
                    "장비 외형만 숨기기 또는 표시",
                    "Hide or show the sprite only",
                ),
            ),
            (
                "r",
                tr(
                    "착용한 방어구의 단축키 재배정",
                    "Reassign worn item letters",
                ),
            ),
        ];
        let lines = if companion.is_some() {
            &help[..6]
        } else {
            &help
        };
        for &(key, text) in lines {
            let mut row = PanelRow::new(list.rows.len() as u64 + 1, [key, text]);
            row.detail = if companion.is_some() {
                tr(
                    "동료의 옷은 즉시 바뀝니다. 정리 화면에서 Esc를 누르면 순서가 적용되고 행동력 100을 소모합니다.",
                    "Your ally changes clothes immediately. Esc on the armor list applies the order and costs 100 moves.",
                )
            } else {
                tr(
                "옷을 순서대로 정리하면 바깥쪽 옷이 먼저 공격을 받습니다. 부담도는 각 부위에 대해 이 옷의 수치와 전체 수치를 표시합니다.",
                "The outermost garment takes a hit first. Each covered part shows this item's encumbrance and the total for that part.",
                )
            }.into();
            list.rows.push(row);
        }
    } else if dialog.question() {
        if let Some(mut row) = garment(world, target, companion, lang) {
            if dialog == Dialog::Letters {
                row.detail = tr(
                    "착용한 옷 전체에 적용합니다.",
                    "This affects all worn armor.",
                )
                .into();
            }
            let allowed = dialog != Dialog::Remove
                || match companion {
                    Some(npc) => world.can_remove_companion_armor(npc, target),
                    None => matches!(world.dress_change(target), Outcome::Removed(_)),
                };
            if allowed {
                list.action('y', tr("예", "Yes"));
            } else {
                row.detail = match companion
                    .is_none()
                    .then(|| world.wear_denial(target))
                    .flatten()
                {
                    Some(why) => {
                        let (ko, en) = super::wear_denial_words(why);
                        tr(ko, en)
                    }
                    None => tr(
                        "지금은 벗을 수 없습니다.",
                        "You cannot remove this item now.",
                    ),
                }
                .into();
            }
            list.rows.push(row);
        }
        list.action('n', tr("아니오", "No"));
        list.escape = Some(tr("아니오", "No"));
    } else if let Some(npc) = companion {
        list.rows = world
            .npc(npc)
            .and_then(|resident| resident.gear.as_ref())
            .into_iter()
            .flat_map(|gear| &gear.carried)
            .filter(|&&item| world.can_wear_companion_armor(npc, item))
            .filter_map(|&item| garment(world, item, Some(npc), lang))
            .collect();
        list.empty = Some(
            tr(
                "동료가 소지한 옷 중 입을 수 있는 것이 없습니다.",
                "Your ally is carrying nothing they can wear.",
            )
            .into(),
        );
        list.action('.', tr("착용", "Equip"));
    } else {
        list.rows = world
            .instances()
            .filter(|it| it.position.is_none() && wearable(world, it.id))
            .filter_map(|it| garment(world, it.id, None, lang))
            .collect();
        list.empty = Some(tr("입을 것이 없습니다.", "You have nothing to wear.").into());
        list.action('.', tr("착용", "Equip"));
    }
    list
}
