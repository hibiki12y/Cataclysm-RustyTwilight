//! Worn armor and the words for a refused garment.

pub(crate) mod sort;
mod window;

use crt_core::{ArmorLayer, WearDenial, World};

use super::{
    panels::{ListPanel, PanelRow},
    Language,
};

/// Both languages of the reason why a garment stays off or on.
pub(crate) fn wear_denial_words(why: WearDenial) -> (&'static str, &'static str) {
    use WearDenial as No;
    match why {
        No::Footwear => (
            "이미 신발을 신고 있습니다!",
            "You're already wearing footwear!",
        ),
        No::OverGear => (
            "다른 장비 위에는 파워 아머를 입을 수 없습니다.",
            "Can't wear power armor over other gear.",
        ),
        No::SecondExoskeleton => (
            "외골격은 하나만 입을 수 있습니다.",
            "Can't wear multiple exoskeletons.",
        ),
        No::NeedsExoskeleton => (
            "파워 아머 부품은 파워 아머와 함께만 입습니다.",
            "Power armor parts need power armor.",
        ),
        No::ExternalOverExoskeleton => (
            "외골격 위에 외부 장갑을 입을 수 없습니다.",
            "Can't wear externals over an exoskeleton.",
        ),
        No::ExternalOverExternal => (
            "외부 장갑은 겹쳐 입을 수 없습니다.",
            "Can't wear externals over one another.",
        ),
        No::PlatingOverPlating => (
            "장갑판은 겹쳐 입을 수 없습니다.",
            "Can't wear overlapping sets of plating.",
        ),
        No::NothingToAttachTo => (
            "부착물을 달 곳이 없습니다.",
            "Nothing to attach the mod to.",
        ),
        No::TooManyMods => (
            "그 부위에는 부착물을 더 달 수 없습니다.",
            "No more mods fit on that body part.",
        ),
        No::UnderPowerArmor => (
            "파워 아머와 함께 입을 수 없습니다.",
            "Can't wear that with power armor.",
        ),
        No::OnlyOne => ("이미 입고 있습니다.", "You already wear enough of those."),
        No::ComponentsWorn => (
            "다른 파워 아머 부품을 먼저 벗어야 합니다.",
            "Take off the other power armor parts first.",
        ),
        No::NoPlateCarrier => (
            "호환되는 장비 없이는 장갑판을 착용할 수 없습니다!",
            "Can't wear mounted armor pieces without a compatible mount!",
        ),
        No::PlateCarrierFull => (
            "착용 가능한 부위보다 장갑판을 더 많이 착용할 수 없습니다!",
            "Can't wear more mounted armor pieces then compatible mount spots!",
        ),
        No::PlatesWorn => (
            "방탄판을 착용하고 있는 동안에는 플레이트 캐리어를 벗을 수 없습니다.",
            "You can't take off a plate carrier while wearing armor plates.",
        ),
        No::HandsTaken => (
            "그걸 입으려면 빈 손이 있어야 합니다.",
            "You don't have a hand free to wear that.",
        ),
    }
}

fn layer_name(lang: Language, layer: ArmorLayer) -> &'static str {
    match layer {
        ArmorLayer::Personal => lang.text("밀착", "personal"),
        ArmorLayer::Underwear => lang.text("속옷", "underwear"),
        ArmorLayer::Regular => lang.text("일반", "regular"),
        ArmorLayer::Waist => lang.text("허리", "waist"),
        ArmorLayer::Outer => lang.text("겉옷", "outer"),
        ArmorLayer::Belted => lang.text("외부 장착", "belted"),
        ArmorLayer::Aura => lang.text("오라", "aura"),
    }
}

/// One row per worn piece, the one that meets a blow first on top.
pub(crate) fn armor_list(world: &World, id: &'static str, lang: Language) -> ListPanel {
    let mut list = ListPanel::new(id, lang.text("옷 겹침 순서", "Armor layers"));
    for (at, item) in world.armor_order().into_iter().rev().enumerate() {
        let Some(kind) = world.instance(item).map(|it| it.kind) else {
            continue;
        };
        let mut name = world
            .item_definition(kind)
            .map_or_else(String::new, |def| lang.item_name(def).to_owned());
        if let Some(side) = super::names::worn_side(world, item, lang) {
            name.push_str(side);
        }
        let layer = world
            .armor_instance_profile(item)
            .map_or("", |p| layer_name(lang, p.layer));
        list.rows.push(PanelRow::new(
            item,
            [(at + 1).to_string(), name, layer.to_owned()],
        ));
    }
    list.empty = Some(lang.text("입은 것이 없습니다.", "Nothing is worn.").into());
    list.action('u', lang.text("바깥으로", "Outward"));
    list.action('d', lang.text("안으로", "Inward"));
    list
}
