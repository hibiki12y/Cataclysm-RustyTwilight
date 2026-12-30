//! The pages of a holster and a bandolier in the use menu, and what the game
//! says about them.
use crt_core::{gates, GearDenial, Item, World};

use super::{marks::Tone, panels::ListPanel, panels::PanelRow, seconds, Language};
use crate::{
    controls::{
        gear::{entry_item, entry_row, Choice, Verb, COUNT},
        uses::PANEL,
        PanelMenu, Session,
    },
    messages::Message,
};

/// A message keeps its plain Korean text in the save, so its names must not
/// wait for the language files of a player.
pub(crate) fn kind_name<'a>(language: Language, world: &'a World, kind: Item) -> &'a str {
    if matches!(language, Language::Ko) {
        return super::names::said_name(language, world, kind);
    }
    let def = world.item_definition(kind);
    def.map_or_else(|| world.item_id(kind), |def| language.item_name(def))
}

pub(crate) fn name(language: Language, world: &World, id: u64) -> String {
    let inside = || {
        let parent = world.instances().find_map(|it| {
            let child = world.nested(it.id).find(|n| n.id == id)?;
            Some(child.kind)
        });
        parent
    };
    let kind = world.instance(id).map(|it| it.kind).or_else(inside);
    kind.map_or_else(String::new, |kind| {
        kind_name(language, world, kind).to_owned()
    })
}

pub(super) fn time(language: Language, world: &World, moves: u32) -> String {
    let cost = seconds(world.elapsed_cost(moves).into());
    format!("{cost}{}", language.text("초", "s"))
}

/// Why the core says no.
pub(crate) fn reason(language: Language, denial: &GearDenial) -> String {
    let (ko, en) = match denial {
        GearDenial::Wielded => (
            "먼저 손에서 내려놓으십시오.",
            "You need to unwield it before using it.",
        ),
        GearDenial::NotCarried => ("먼저 주워 드십시오.", "Pick it up first."),
        GearDenial::Full => ("가득 찼습니다.", "It is full."),
        GearDenial::TooBig => ("너무 커서 들어가지 않습니다.", "It is too big to fit."),
        GearDenial::TooSmall => ("너무 작아서 걸리지 않습니다.", "It is too small to fit."),
        GearDenial::TooHeavy => ("너무 무겁습니다.", "It is too heavy."),
        GearDenial::Active => (
            "켜진 물건은 넣을 수 없습니다.",
            "Putting it in while it is on is a bad idea.",
        ),
        GearDenial::WrongKind | GearDenial::WrongAmmo => {
            ("여기에는 넣을 수 없습니다.", "That does not go in there.")
        }
        GearDenial::DifferentAmmo => (
            "이미 다른 탄약이 들어 있습니다.",
            "It already holds another kind.",
        ),
        GearDenial::Worn => ("먼저 벗으십시오.", "Take it off first."),
        GearDenial::CannotUnwield => ("손에서 뗄 수 없습니다.", "You cannot let go of it."),
        GearDenial::HandsBusy => ("손에 들 수 없습니다.", "You cannot wield that now."),
        GearDenial::NoRoom => (
            "손에 든 것을 넣을 공간이 없습니다.",
            "You have no room for what is in your hands.",
        ),
        GearDenial::Empty => ("비어있습니다.", "It is empty."),
        GearDenial::Mounted => (
            "탑승 중에는 할 수 없습니다.",
            "You cannot do that while mounted.",
        ),
        GearDenial::Underwater => (
            "물속에서는 할 수 없습니다.",
            "You cannot do that while underwater.",
        ),
        GearDenial::TooDark => ("보이지 않아 바느질할 수 없습니다!", "You can't see to sew!"),
        GearDenial::Thread { need } => {
            let needs = language.text("필요한 충전량:", "Charges needed:");
            return format!("{needs} {need}");
        }
        GearDenial::Material { .. } => ("재료가 모자랍니다.", "Not enough material."),
        GearDenial::Incompatible => (
            "이 옷에는 할 수 없는 개조입니다.",
            "It is incompatible with this garment.",
        ),
        GearDenial::AlreadyResized => ("이미 크기를 바꿨습니다.", "It is already resized."),
        GearDenial::NotGarment => (
            "이 도구로는 손댈 수 없습니다.",
            "That tool cannot work on it.",
        ),
        GearDenial::NotSewingTool => (
            "맞는 수선 도구나 재료가 없습니다.",
            "You have no fitting tool or material.",
        ),
        GearDenial::NeedsWork => (
            "먼저 수선하거나 맞춰야 합니다.",
            "It needs repair or fitting first.",
        ),
        GearDenial::NothingToLearn => (
            "그 행동에서 아무것도 배운 것이 없습니다.",
            "You won't learn anything more by doing that.",
        ),
        _ => ("지금은 할 수 없습니다.", "You cannot do that now."),
    };
    language.text(ko, en).to_owned()
}

/// What went in or came out, and the time that it took.
pub(crate) fn done(
    world: &World,
    choice: Choice,
    host: Option<Item>,
    other: Option<Item>,
    moves: u32,
) -> Message {
    let named =
        |language, kind: Option<Item>| kind.map_or("", |kind| kind_name(language, world, kind));
    let (ko_host, ko_other) = (named(Language::Ko, host), named(Language::Ko, other));
    let (host, other) = (named(Language::En, host), named(Language::En, other));
    let took = |language: Language| time(language, world, moves);
    let (ko, en) = match choice.verb {
        Verb::Draw => (
            format!(
                "{ko_other}: {ko_host}에서 꺼냈습니다 ({}).",
                took(Language::Ko)
            ),
            format!("You draw your {other} ({}).", took(Language::En)),
        ),
        Verb::Store => (
            format!(
                "{ko_other}: {ko_host}에 넣었습니다 ({}).",
                took(Language::Ko)
            ),
            format!("You holster your {other} ({}).", took(Language::En)),
        ),
        Verb::Load => (
            format!(
                "{ko_other}: {ko_host}에 채웠습니다 ({}).",
                took(Language::Ko)
            ),
            format!(
                "You store the {other} in your {host} ({}).",
                took(Language::En)
            ),
        ),
        Verb::Unload => (
            format!("{ko_host}: 비웠습니다."),
            format!("You unload your {host}."),
        ),
        // The sewing verbs have their own words.
        _ => (String::new(), String::new()),
    };
    Message::new(Tone::Good, &ko, &en)
}

/// The rows of the use menu for carried holsters and bandoliers.
pub(crate) fn entries(game: &Session, language: Language) -> Vec<PanelRow> {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let holsters = world.in_wave(gates::ITEMS_HOLSTERS);
    world
        .instances()
        .filter(|it| it.position.is_none())
        .filter_map(|it| {
            if world.sewing_spec(it.id).is_some() {
                return super::gear_sewing::entry(world, it.id, language);
            }
            if !holsters {
                return None;
            }
            let (label, inside) = if let Some(spec) = world.holster_spec(it.id) {
                let held = world.nested(it.id).filter(|n| n.depth == 1).count();
                (
                    tr("넣고 꺼내기", "Holster"),
                    format!("{held}/{}", spec.multi),
                )
            } else {
                let spec = world.bandolier_spec(it.id)?;
                let rounds = world.bandolier_load(it.id).map_or(0, |(_, n)| n);
                (
                    tr("탄약 수납", "Store ammo"),
                    format!("{rounds}/{}", spec.capacity),
                )
            };
            let title = kind_name(language, world, it.kind).to_owned();
            let cells = [title, label.to_owned(), inside];
            let mut row = PanelRow::new(entry_row(it.id)?, cells);
            row.enabled = world.weapon_instance() != Some(it.id);
            row.detail = if row.enabled {
                format!("{label}: {}", tr("Enter로 엽니다.", "Enter opens it."))
            } else {
                format!("{label}: {}", reason(language, &GearDenial::Wielded))
            };
            Some(row)
        })
        .collect()
}

/// One row of a page: what it does, and for the chosen one its time or the
/// reason against it.
fn row(
    language: Language,
    world: &World,
    menu: &PanelMenu,
    choice: Choice,
    cells: [String; 3],
    first: bool,
) -> Option<PanelRow> {
    let id = choice.row()?;
    let mut row = PanelRow::new(id, cells);
    let chosen = menu.row.map_or(first, |row| row == id);
    if chosen {
        let mut trial = world.clone();
        let result = match choice.verb {
            Verb::Draw => trial.draw_holstered(choice.host, choice.other),
            Verb::Store => trial.holster_item(choice.host, choice.other),
            Verb::Load => trial.load_bandolier(choice.host, choice.other, u16::MAX),
            Verb::Unload => trial.unload_bandolier(choice.host),
            _ => return Some(row),
        };
        let what = format!("{} {}", row.cells[0], row.cells[1]);
        row.detail = match result {
            Ok(moves) => format!("{what}: {}", time(language, world, moves)),
            Err(error) => {
                let denial = error.downcast_ref::<GearDenial>();
                row.enabled = false;
                let why = denial.map_or_else(
                    || reason(language, &GearDenial::Closed),
                    |denial| reason(language, denial),
                );
                format!("{what}: {why}")
            }
        };
    }
    Some(row)
}

/// The page of the holster or bandolier that `key` names.
pub(crate) fn page(game: &Session, key: u64, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    if let Some(list) = super::gear_sewing::page(game, key, menu, language) {
        return list;
    }
    let host =
        entry_item(key).filter(|&id| world.instance(id).is_some_and(|it| it.position.is_none()));
    let Some(host) = host else {
        let title = tr("이 물품은 더 없습니다", "That item is gone");
        return ListPanel::new(PANEL.id, title);
    };
    let mut choices: Vec<(Choice, [String; 3])> = Vec::new();
    let carried = || world.instances().filter(|it| it.position.is_none());
    if world.holster_spec(host).is_some() {
        for held in world.nested(host).filter(|n| n.depth == 1) {
            let choice = Choice {
                verb: Verb::Draw,
                host,
                other: held.id,
                extra: 0,
            };
            let cells = [
                tr("꺼내기", "Draw").to_owned(),
                kind_name(language, world, held.kind).to_owned(),
                String::new(),
            ];
            choices.push((choice, cells));
        }
        for it in carried() {
            let wielded = world.weapon_instance() == Some(it.id);
            if (it.equipped && !wielded) || !world.can_holster(host, it.id) {
                continue;
            }
            let choice = Choice {
                verb: Verb::Store,
                host,
                other: it.id,
                extra: 0,
            };
            let state = if wielded {
                tr("손에 듦", "wielded")
            } else {
                ""
            };
            let cells = [
                tr("넣기", "Holster").to_owned(),
                kind_name(language, world, it.kind).to_owned(),
                state.to_owned(),
            ];
            choices.push((choice, cells));
        }
    } else {
        if let Some((pack, rounds)) = world.bandolier_load(host) {
            let choice = Choice {
                verb: Verb::Unload,
                host,
                other: 0,
                extra: 0,
            };
            let cells = [
                tr("비우기", "Unload").to_owned(),
                name(language, world, pack),
                format!("×{rounds}"),
            ];
            choices.push((choice, cells));
        }
        for it in world.instances() {
            if world.bandolier_room(host, it.id).is_err() {
                continue;
            }
            let choice = Choice {
                verb: Verb::Load,
                host,
                other: it.id,
                extra: 0,
            };
            let cells = [
                tr("채우기", "Store").to_owned(),
                kind_name(language, world, it.kind).to_owned(),
                match it.position {
                    Some(_) => format!("×{} {}", world.item_units(it.id), tr("바닥", "floor")),
                    None => format!("×{}", world.item_units(it.id)),
                },
            ];
            choices.push((choice, cells));
        }
    }
    let title = if choices.is_empty() {
        format!(
            "{}: {}",
            name(language, world, host),
            tr("넣을 것이 없습니다", "nothing to put in")
        )
    } else {
        name(language, world, host)
    };
    let mut list = ListPanel::new(PANEL.id, title);
    list.rows = choices
        .into_iter()
        .enumerate()
        .filter_map(|(at, (choice, cells))| row(language, world, menu, choice, cells, at == 0))
        .collect();
    list.action('.', tr("실행", "Do it"));
    if world.bandolier_spec(host).is_some() {
        list.action(COUNT, tr("수량", "Count"));
    }
    list
}
