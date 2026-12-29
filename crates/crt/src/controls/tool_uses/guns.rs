//! The gun repair kits: BN `iuse::gun_clean`, which mends faults, and
//! `iuse::gun_repair`. The work is the same as in the item list.

use anyhow::{Context, Result};
use crt_core::{
    crafting::{GunRepairDenial, ItemWork},
    World,
};

use super::screens::{Page, Screen, Words};
use crate::{
    controls::{
        panels::{Said, Step},
        Session,
    },
    messages::Message,
    view::{marks::Tone, seconds, Language},
};

/// A row of a method is its place above the id of the gun.
const METHOD: u64 = 1 << 22;

pub(super) const CLEAN: Screen = Screen {
    refused: |world, _| guns(world).is_empty().then(no_gun),
    page: |page| {
        if page.target == 0 {
            return list(
                page,
                "손질하거나 보수할 총기를 선택하세요",
                "Select the firearm to clean or mend",
            );
        }
        let (world, language) = (page.world, page.language);
        let recipes = world.map().catalog().recipe_catalog().ok();
        page.title("어느 부분을 보수합니까?", "Mend which fault?");
        for (place, (method, service)) in (1..).zip(world.gun_maintenance_options(page.target)) {
            let name = language.maintenance_label(recipes, &method, false, "");
            let time = format!("{}s", seconds(service.moves.into()));
            page.cells(place * METHOD + page.target, [name.into_owned(), time]);
        }
        Some(())
    },
    choose: |game, pick| {
        let gun = pick.target % METHOD;
        let world = &game.mission.world;
        let mut options = world.gun_maintenance_options(gun).into_iter();
        let Some(place) = (pick.target / METHOD).checked_sub(1) else {
            if options.len() == 0 {
                return Err(said(
                    "청소나 보수가 필요한 부분이 없습니다.",
                    "There's nothing you can clean or mend with this.",
                ));
            }
            return pick.open(gun);
        };
        let (method, _) = options.nth(place as usize).context("no such fault")?;
        if world.gun_maintenance_preview(gun, method.clone()).is_err() {
            return Err(said(
                "필요한 기술, 도구나 재료가 부족합니다.",
                "You lack the skill, the tools or the materials.",
            ));
        }
        work(game, gun, ItemWork::Maintain(method))
    },
};

pub(super) const REPAIR: Screen = Screen {
    refused: |world, _| {
        use GunRepairDenial::{Mounted, Skill, Underwater};
        let guns = guns(world);
        let Some(&gun) = guns.first() else {
            return Some(no_gun());
        };
        let denial = world.gun_repair_preview(gun).err()?;
        matches!(denial, Underwater | Mounted | Skill(..=7)).then(|| refused(world, gun, &denial))
    },
    page: |page| {
        list(
            page,
            "수리할 총기를 선택하세요",
            "Select the firearm to repair",
        )
    },
    choose: |game, pick| {
        let world = &game.mission.world;
        if let Err(denial) = world.gun_repair_preview(pick.target) {
            let (ko, en) = refused(world, pick.target, &denial);
            return Err(said(&ko, &en));
        }
        work(game, pick.target, ItemWork::Repair)
    },
};

fn said(ko: &str, en: &str) -> anyhow::Error {
    Said(Message::new(Tone::Plain, ko, en)).into()
}

fn no_gun() -> Words {
    (
        "총기를 갖고 있지 않습니다.".to_owned(),
        "You do not have a firearm.".to_owned(),
    )
}

fn guns(world: &World) -> Vec<u64> {
    let carried = world.instances().filter(|it| it.position.is_none());
    let mut guns: Vec<_> = carried.map(|it| it.id).collect();
    guns.retain(|&id| world.firearm(id) && id < METHOD);
    guns.sort_unstable();
    guns
}

fn list(page: &mut Page, ko: &str, en: &str) -> Option<()> {
    let (world, language) = (page.world, page.language);
    page.title(ko, en);
    for id in guns(world) {
        let name = language.item_name_of(world, world.instance(id)?.kind);
        let faults = world.gun_maintenance_options(id).len();
        let wear = world.gun_damage(id).unwrap_or(0);
        let state = match (faults, wear) {
            (0, 0) => String::new(),
            (0, _) => format!("{} {wear}", language.text("손상", "damage")),
            (_, 0) => format!("{} {faults}", language.text("결함", "faults")),
            _ => format!(
                "{} {wear}, {} {faults}",
                language.text("손상", "damage"),
                language.text("결함", "faults")
            ),
        };
        page.cells(id, [name.to_owned(), state]);
    }
    Some(())
}

fn refused(world: &World, gun: u64, denial: &GunRepairDenial) -> Words {
    let name = |language: Language| {
        let kind = world.instance(gun).map(|it| it.kind);
        kind.map_or("", |kind| {
            crate::view::names::said_name(language, world, kind)
        })
    };
    let (ko, en) = (name(Language::Ko), name(Language::En));
    let (ko, en) = match denial {
        GunRepairDenial::Underwater => (
            "수중에서는 할 수 없습니다.",
            "You can't do that while underwater.",
        ),
        GunRepairDenial::Mounted => (
            "탑승 중에는 할 수 없습니다.",
            "You cannot do that while mounted.",
        ),
        GunRepairDenial::Skill(8..) => {
            return (
                format!("{ko}은(는) 수리할 필요가 없습니다. 기계공학 기술이 충분히 높다면 성능을 향상시킬 수 있을 것 같습니다."),
                format!("Your {en} is already in peak condition.  With a higher mechanics skill, you might be able to improve it."),
            )
        }
        GunRepairDenial::Skill(_) => (
            "이 수리 키트를 사용하려면 기계공학 기술이 2 이상 필요합니다.",
            "You need a mechanics skill of 2 to use this repair kit.",
        ),
        GunRepairDenial::NoRepair => {
            return (
                format!("{ko}을(를) 수리할 수 없습니다."),
                format!("You cannot repair your {en}."),
            )
        }
        GunRepairDenial::Best => {
            return (
                format!("이 방법으로는 더이상 {ko}을(를) 강화할 수 없습니다."),
                format!("You cannot improve your {en} any more this way."),
            )
        }
        GunRepairDenial::NotCarried | GunRepairDenial::NotFirearm => {
            ("그것은 총기가 아닙니다!", "That isn't a firearm!")
        }
        GunRepairDenial::NoPower { charges, .. } => {
            return (
                format!("충전량이 {charges} 이상 필요합니다."),
                format!("Needs at least {charges} charges."),
            )
        }
        GunRepairDenial::NoKit => (
            "총기 수리 도구가 필요합니다.",
            "You need a gun repair kit.",
        ),
    };
    (ko.to_owned(), en.to_owned())
}

fn work(game: &mut Session, gun: u64, work: ItemWork) -> Result<Step> {
    game.mission.item_work(gun, work)?;
    if let Some(message) = crate::view::unfinished::worked(&game.mission) {
        game.tell(message);
    }
    Ok(Step::Changed)
}
