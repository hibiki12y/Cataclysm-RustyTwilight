//! The pages of a sewing tool in the use menu: its clothes, the mods of one
//! garment and the question before a mod is destroyed, and what the game says.
use crt_core::{FigureKind, Item, ModOutcome, ModReport, World};

use super::{
    gear::{kind_name, name, reason, time},
    marks::Tone,
    panels::{ListPanel, PanelRow},
    Language,
};
use crate::{
    controls::{
        gear::{entry_item, entry_row, mod_at, Choice, Verb},
        uses::PANEL,
        PanelMenu, Session,
    },
    messages::Message,
};

/// The short name of a mod in both languages.
fn mod_name(language: Language, id: &str) -> &str {
    let (ko, en) = match id {
        "leather_padded" => ("가죽 덧댐", "Leather padding"),
        "steel_padded" => ("강철 덧댐", "Steel padding"),
        "hard_steel_padded" => ("경화강 덧댐", "Hard steel padding"),
        "alloy_padded" => ("초합금 덧댐", "Superalloy padding"),
        "kevlar_padded" => ("케블라 덧댐", "Kevlar padding"),
        "carbon_fiber_padded" => ("탄소섬유 함침", "Carbon fiber"),
        "nomex_padded" => ("노멕스 덧댐", "Nomex padding"),
        "furred" => ("모피 안감", "Fur lining"),
        "wooled" => ("양모 안감", "Wool lining"),
        "resized_large" | "resized_large_metal" => ("크게 늘리기", "Resize larger"),
        "resized_small" | "resized_small_metal" => ("작게 줄이기", "Resize smaller"),
        "pocketed" => ("주머니 달기", "Pockets"),
        _ => return id,
    };
    language.text(ko, en)
}

fn material_name<'a>(language: Language, world: &'a World, id: &'a str) -> &'a str {
    let kind = world.map().catalog().item_kind(id);
    kind.map_or(id, |kind| kind_name(language, world, kind))
}

/// The row of the use menu for a sewing tool.
pub(super) fn entry(world: &World, tool: u64, language: Language) -> Option<PanelRow> {
    let kind = world.instance(tool)?.kind;
    let label = language.text("옷 개조", "Modify clothing");
    let charges = format!("×{}", world.sewing_thread(tool));
    let cells = [
        kind_name(language, world, kind).to_owned(),
        label.to_owned(),
        charges,
    ];
    let mut row = PanelRow::new(entry_row(tool)?, cells);
    let ready = world.sewing_ready(tool);
    row.enabled = ready.is_ok();
    row.detail = match ready {
        Ok(_) => format!(
            "{label}: {}",
            language.text("Enter로 엽니다.", "Enter opens it.")
        ),
        Err(denial) => format!("{label}: {}", reason(language, &denial)),
    };
    Some(row)
}

/// The page that `key` names, if it is one of a sewing tool.
pub(super) fn page(
    game: &Session,
    key: u64,
    menu: &PanelMenu,
    language: Language,
) -> Option<ListPanel> {
    let world = &game.mission.world;
    if let Some(tool) = entry_item(key) {
        world.sewing_spec(tool)?;
        return Some(garments(world, tool, language));
    }
    let choice = Choice::read(key)?;
    let list = match choice.verb {
        Verb::Garment => mods(world, choice, menu, language),
        Verb::Remove => confirm(world, choice, language),
        _ => return None,
    };
    Some(list)
}

fn titled(title: String, rows: Vec<PanelRow>, language: Language) -> ListPanel {
    let mut list = ListPanel::new(PANEL.id, title);
    list.rows = rows;
    list.action('.', language.text("실행", "Do it"));
    list
}

fn garments(world: &World, tool: u64, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let rows = world
        .sewing_garments(tool)
        .into_iter()
        .filter_map(|garment| {
            let choice = Choice {
                verb: Verb::Garment,
                host: tool,
                other: garment,
                extra: 0,
            };
            let worn = world.instance(garment).is_some_and(|it| it.equipped);
            let count = world.clothing_mods_of(garment).len();
            let cells = [
                name(language, world, garment),
                if worn { tr("착용", "worn") } else { "" }.to_owned(),
                format!("{} {count}", tr("개조", "mods")),
            ];
            let mut row = PanelRow::new(choice.row()?, cells);
            row.detail = tr("Enter로 개조를 고릅니다.", "Enter lists the mods.").into();
            Some(row)
        })
        .collect::<Vec<_>>();
    let title = if rows.is_empty() {
        tr("개조할 옷이 없습니다", "No clothing to modify")
    } else {
        tr("어느 옷을 개조합니까?", "Which clothing do you modify?")
    };
    titled(title.to_owned(), rows, language)
}

/// Before and after of the figures that a mod changes.
fn changes(world: &World, garment: u64, mod_id: &str, language: Language) -> String {
    let Some(flag) = world
        .map()
        .catalog()
        .clothing_mod(mod_id)
        .map(|m| m.flag.clone())
    else {
        return String::new();
    };
    let mut after = world.clone();
    let toggled = after.update_item_state(garment, |state| {
        if !state.clothing_mods.remove(&flag) {
            state.clothing_mods.insert(flag.clone());
        }
    });
    if toggled.is_err() {
        return String::new();
    }
    let value = |world: &World, kind: FigureKind| {
        let found = world.figures(garment).into_iter().find(|f| f.kind == kind);
        found.map_or(0., |f| f.value)
    };
    [
        (FigureKind::Warmth, "보온력", "Warmth"),
        (FigureKind::Encumbrance, "장애", "Encumb."),
        (FigureKind::GuardBash, "타격", "Bash"),
        (FigureKind::GuardCut, "절단", "Cut"),
        (FigureKind::GuardBullet, "탄환", "Bullet"),
        (FigureKind::GuardAcid, "강산", "Acid"),
        (FigureKind::GuardFire, "화염", "Fire"),
        (FigureKind::Storage, "저장 공간", "Storage"),
    ]
    .into_iter()
    .filter_map(|(kind, ko, en)| {
        let (old, new) = (value(world, kind), value(&after, kind));
        (old != new).then(|| format!("{} {old}→{new}", language.text(ko, en)))
    })
    .collect::<Vec<_>>()
    .join(", ")
}

fn mods(world: &World, choice: Choice, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let Choice {
        host: tool,
        other: garment,
        ..
    } = choice;
    let spec = world.sewing_spec(tool);
    let Some(spec) = spec.filter(|_| world.sewing_garments(tool).contains(&garment)) else {
        return ListPanel::new(PANEL.id, tr("이 물품은 더 없습니다", "That item is gone"));
    };
    let mut rows = Vec::new();
    for (at, mod_id) in (0u64..).zip(&spec.mods) {
        let offer = world.sewing_offer(tool, garment, mod_id);
        let installed = offer.as_ref().is_ok_and(|o| o.installed);
        let choice = Choice {
            verb: if installed {
                Verb::Remove
            } else {
                Verb::Install
            },
            host: tool,
            other: garment,
            extra: at,
        };
        let cost = offer.as_ref().ok().filter(|o| !o.installed).map(|o| {
            let material = material_name(language, world, &o.material);
            format!("{material}×{} {}{}", o.count, tr("충전 ", "chg "), o.thread)
        });
        let cells = [
            if installed {
                tr("없애기", "Destroy")
            } else {
                tr("달기", "Add")
            }
            .to_owned(),
            mod_name(language, mod_id).to_owned(),
            cost.unwrap_or_default(),
        ];
        let Some(id) = choice.row() else { continue };
        let mut row = PanelRow::new(id, cells);
        row.enabled = offer.is_ok();
        if menu.row.map_or(rows.is_empty(), |chosen| chosen == id) {
            let what = mod_name(language, mod_id);
            row.detail = match offer {
                Ok(_) => format!("{what}: {}", changes(world, garment, mod_id, language)),
                Err(crt_core::GearDenial::Material { item, need }) => format!(
                    "{what}: {} {}×{need}",
                    tr("재료가 모자랍니다.", "Not enough material."),
                    material_name(language, world, &item)
                ),
                Err(denial) => format!("{what}: {}", reason(language, &denial)),
            };
        }
        rows.push(row);
    }
    if world.sewing_practice_offered(garment) {
        let choice = Choice {
            verb: Verb::Practice,
            ..choice
        };
        if let Some(id) = choice.row() {
            let cells = [
                tr("연습", "Practice").to_owned(),
                tr("바느질 연습", "Tailoring practice").to_owned(),
                String::new(),
            ];
            let mut row = PanelRow::new(id, cells);
            if menu.row == Some(id) {
                let trial = world.clone().practice_sewing(garment);
                row.detail = match trial {
                    Ok(moves) => format!(
                        "{}: {}",
                        tr("옷이 상할 수 있습니다", "It may damage the garment"),
                        time(language, world, moves)
                    ),
                    Err(error) => {
                        row.enabled = false;
                        let denial = error.downcast_ref::<crt_core::GearDenial>();
                        denial.map_or_else(String::new, |d| reason(language, d))
                    }
                };
            }
            rows.push(row);
        }
    }
    titled(name(language, world, garment), rows, language)
}

fn confirm(world: &World, choice: Choice, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let Choice {
        host: tool,
        other: garment,
        extra,
        ..
    } = choice;
    let offer = mod_at(world, tool, extra)
        .filter(|id| {
            world
                .sewing_offer(tool, garment, id)
                .is_ok_and(|o| o.installed)
        })
        .and_then(|mod_id| {
            let choice = Choice {
                verb: Verb::Destroy,
                ..choice
            };
            let cells = [
                tr("없애기", "Destroy").to_owned(),
                mod_name(language, &mod_id).to_owned(),
                String::new(),
            ];
            let mut row = PanelRow::new(choice.row()?, cells);
            row.detail = format!(
                "{} {}",
                tr(
                    "확실합니까? 재료는 돌려받지 못합니다.",
                    "Are you sure? You will not gain any materials back."
                ),
                changes(world, garment, &mod_id, language)
            );
            Some(row)
        });
    titled(
        name(language, world, garment),
        offer.into_iter().collect(),
        language,
    )
}

fn garment_name<'a>(language: Language, world: &'a World, garment: Option<Item>) -> &'a str {
    garment.map_or("", |kind| kind_name(language, world, kind))
}

/// BN's words for the outcome of one attempt.
pub(crate) fn sewn(world: &World, garment: Option<Item>, report: &ModReport) -> Message {
    let ko_what = garment_name(Language::Ko, world, garment);
    let what = garment_name(Language::En, world, garment);
    let (tone, ko, en) = match report.outcome {
        ModOutcome::Installed => (
            Tone::Good,
            format!("{ko_what}: 개조했습니다."),
            format!("You modify your {what}!"),
        ),
        ModOutcome::InstalledCostly => (
            Tone::Good,
            format!("{ko_what}: 개조했지만 실을 많이 낭비했습니다."),
            format!("You modify your {what}, but waste a lot of charges."),
        ),
        ModOutcome::FailedMaterial => (
            Tone::Danger,
            "옷을 개조하지 못하고 실과 재료를 낭비했습니다.".to_owned(),
            "You fail to modify the clothing, and you waste charges and materials.".to_owned(),
        ),
        ModOutcome::FailedDamaged => (
            Tone::Danger,
            format!("{ko_what}: 개조하다가 망가뜨렸습니다!"),
            format!("You damage your {what} trying to modify it!"),
        ),
        ModOutcome::Destroyed => (
            Tone::Danger,
            format!("{ko_what}: 망가져 없어졌습니다!"),
            format!("You destroy your {what}!"),
        ),
    };
    Message::new(tone, &ko, &en)
}

pub(crate) fn destroyed(world: &World, garment: Option<Item>, mod_id: &str) -> Message {
    let ko_what = garment_name(Language::Ko, world, garment);
    let what = garment_name(Language::En, world, garment);
    Message::new(
        Tone::Good,
        &format!(
            "{ko_what}: {}을(를) 없앴습니다.",
            mod_name(Language::Ko, mod_id)
        ),
        &format!(
            "You remove the {} from your {what}.",
            mod_name(Language::En, mod_id).to_lowercase()
        ),
    )
}

pub(crate) fn practised(world: &World, garment: u64, moves: u32) -> Message {
    let ko_what = name(Language::Ko, world, garment);
    let what = name(Language::En, world, garment);
    let ko = format!(
        "바느질을 연습했습니다 ({}). {ko_what}",
        time(Language::Ko, world, moves)
    );
    let en = format!(
        "You practice tailoring on your {what} ({}).",
        time(Language::En, world, moves)
    );
    Message::new(Tone::Good, &ko, &en)
}
