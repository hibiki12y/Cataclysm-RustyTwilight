//! BN's reload and unload selectors share a physical target list. A second
//! page chooses the ammunition, the item to stow, or the other vessel.
//! Only the final physical ids and quantity belong to the replay.
mod ejection;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{gates, Action, Item, Outcome, World};

use crate::{
    controls::{
        gear::COUNT,
        panels::{After, Deed, Page, PanelDef, PanelMenu, Step, NO_ROW},
        uses, Session,
    },
    messages::Message,
    view::{
        gear::kind_name,
        marks::Tone,
        panels::{ListPanel, PanelRow},
        seconds, Language,
    },
};

pub(in crate::controls) const RELOAD: PanelDef = PanelDef {
    id: "reload-item",
    key: None,
    label: ("내용물 넣기", "Reload item"),
    available: |game| {
        game.mission.scenario_world()
            && !game.mission.phase.finished()
            && game.mission.world.hp() > 0
            && !game
                .mission
                .world
                .boarded_vehicle()
                .is_some_and(|v| v.speed != 0)
    },
    open: |_| Step::Free,
    content: |game, menu, language| list(&game.mission.world, menu, language, true),
    choose: |game, row, deed| choose(game, row, deed, true),
};

pub(in crate::controls) const UNLOAD: PanelDef = PanelDef {
    id: "unload-item",
    label: ("내용물 회수", "Unload item"),
    content: |game, menu, language| list(&game.mission.world, menu, language, false),
    choose: |game, row, deed| choose(game, row, deed, false),
    ..RELOAD
};

// Two 26-bit ids fit exactly in a browser number. The first page uses
// just the target, the second page always names both physical items.
const RADIX: u64 = 1 << 26;
const ROUNDS: &str = "rounds";
/// The page of one gun that has more than one part to load. It is no row,
/// so it need not fit in a browser number.
const HOST: u64 = 1 << 60;

fn host_of(page: u64) -> Option<u64> {
    (page & HOST != 0).then_some(page & !HOST)
}

fn pair(target: u64, source: u64) -> Option<u64> {
    ((1..RADIX).contains(&target) && (1..RADIX).contains(&source)).then(|| target * RADIX + source)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Task {
    Load,
    Select,
    Eject,
    Empty,
    Store,
    FillBandolier,
    InsertCell,
    ReloadTool,
    RemoveCell,
    Refill,
    Pour,
}

impl Task {
    fn needs_source(self) -> bool {
        !matches!(self, Self::Eject | Self::Empty | Self::RemoveCell)
    }

    fn label(self, lang: Language) -> &'static str {
        let (ko, en) = match self {
            Self::Load => ("재장전", "Reload"),
            Self::Select => ("기본 탄약 선택", "Choose default ammo"),
            Self::Eject => ("탄창 분리", "Eject magazine"),
            Self::Empty => ("비우기", "Unload"),
            Self::Store => ("넣기", "Holster"),
            Self::FillBandolier => ("채우기", "Store rounds"),
            Self::InsertCell => ("전원 또는 연료 장착", "Insert battery or tank"),
            Self::ReloadTool => ("재장전", "Reload"),
            Self::RemoveCell => ("전원 또는 연료 분리", "Remove battery or tank"),
            Self::Refill => ("한 단위 채우기", "Refill one portion"),
            Self::Pour => ("한 단위 따르기", "Pour one portion"),
        };
        lang.text(ko, en)
    }
}

struct Target {
    id: u64,
    host: u64,
    kind: Item,
    task: Task,
    contents: Option<Item>,
    capacity: String,
    moves: Option<u32>,
}

fn targets(world: &World, reload: bool) -> Vec<Target> {
    let mut targets = Vec::new();
    for t in world.ammo_targets() {
        if (reload && !t.reload) || (!reload && t.unload_moves.is_none()) {
            continue;
        }
        let task = match (reload, t.select_only, t.installed) {
            (true, true, _) => Task::Select,
            (true, false, _) => Task::Load,
            (false, _, Some(_)) => Task::Eject,
            _ => Task::Empty,
        };
        let capacity = if t.capacity > 0 {
            format!("{}/{}", t.rounds, t.capacity)
        } else {
            String::new()
        };
        targets.push(Target {
            id: t.id,
            host: t.host,
            kind: t.kind,
            task,
            contents: t.installed.or(t.ammo),
            capacity,
            moves: (!reload).then_some(t.unload_moves).flatten(),
        });
    }
    let gear = world.in_wave(gates::ITEMS_HOLSTERS);
    for it in world.reload_items() {
        let carried = it.position.is_none() && world.weapon_instance() != Some(it.id);
        let bandolier = gear.then(|| world.bandolier_spec(it.id)).flatten();
        let holster = gear.then(|| world.holster_spec(it.id)).flatten();
        let vessel = world.item_definition(it.kind).and_then(|d| d.container);
        let mut target = Target {
            id: it.id,
            host: it.id,
            kind: it.kind,
            task: Task::Empty,
            contents: None,
            capacity: String::new(),
            moves: None,
        };
        let removable = if reload {
            None
        } else {
            world.removable_tool_cell(it.id)
        };
        if reload && world.can_load_tool_cell(it.id) {
            target.task = Task::InsertCell;
        } else if reload && world.can_reload_embedded_tool(it.id) {
            let charges = world.tool_charges(it.id).unwrap_or(0);
            let capacity = world.tool_capacity(it.id);
            target.capacity = format!("{charges}/{capacity}");
            target.task = Task::ReloadTool;
        } else if let Some((_, cell, moves)) = removable {
            target.task = Task::RemoveCell;
            target.contents = Some(cell);
            target.moves = Some(moves);
        } else if let Some(spec) = bandolier.as_ref().filter(|_| reload && carried) {
            let rounds = world.bandolier_load(it.id).map_or(0, |(_, n)| n);
            let capacity = spec.capacity;
            if rounds >= capacity {
                continue;
            }
            target.capacity = format!("{rounds}/{capacity}");
            target.task = Task::FillBandolier;
        } else if let Some(spec) = holster.as_ref().filter(|_| reload && carried) {
            let held = world.nested(it.id).filter(|n| n.depth == 1).count();
            let capacity = spec.multi;
            if held >= capacity {
                continue;
            }
            target.capacity = format!("{held}/{capacity}");
            target.task = Task::Store;
        } else if !reload
            && (bandolier.is_some() || holster.is_some() || vessel.is_some())
            && world.nested(it.id).next().is_some()
        {
            // BN's U charges handling per item for every solid container,
            // including bandoliers with a separate, free use action.
            let Ok(report) = world.empty_preview(it.id) else {
                continue;
            };
            target.moves = Some(report.moves);
            target.contents = report.items.first().map(|&(_, kind, _)| kind);
            target.capacity = format!("×{}", report.items.len());
        } else if vessel.is_some_and(|v| v.watertight) && !world.nested(it.id).any(|n| n.depth == 1)
        {
            let liquid = world.contents(it.id);
            // BN reloads no open vessel. A liquid is poured into it.
            let open = vessel.is_some_and(|v| !v.seals);
            if reload && open && world.in_wave(gates::ITEMS_FILL_BUCKETS) {
                continue;
            }
            if !reload && liquid.is_none() {
                continue;
            }
            if let Some(stack) = liquid {
                if reload && world.remaining_charges(it.id, stack.kind) == 0 {
                    continue;
                }
                target.contents = Some(stack.kind);
                target.capacity = format!("×{}", stack.charges);
            }
            target.task = if reload { Task::Refill } else { Task::Pour };
        } else {
            continue;
        }
        if !targets.iter().any(|t| t.id == it.id) {
            targets.push(target);
        }
    }
    targets.retain(|t| (1..RADIX).contains(&t.id));
    targets
}

/// The items that the first window of the command names.
pub(in crate::controls) fn hosts(world: &World, reload: bool) -> BTreeSet<u64> {
    targets(world, reload).iter().map(|t| t.host).collect()
}

/// Whether there is something to load into this item. None if it takes nothing.
pub(in crate::controls) fn supplied(world: &World, host: u64) -> Option<bool> {
    let mut found = targets(world, true);
    found.retain(|t| t.host == host);
    (!found.is_empty()).then(|| found.iter().any(|t| !sources(world, t).is_empty()))
}

struct Source {
    id: u64,
    kind: Item,
    contents: Option<Item>,
    holder: Option<Item>,
    rounds: Option<u32>,
    quantity: u16,
    moves: Option<u32>,
    selected: bool,
    insert: bool,
}

fn sources(world: &World, target: &Target) -> Vec<Source> {
    if matches!(target.task, Task::Load | Task::Select) {
        return world
            .reload_offers(target.id)
            .into_iter()
            .map(|offer| {
                let source = offer.source;
                Source {
                    id: source.id,
                    kind: source.kind,
                    contents: source.ammo.filter(|kind| *kind != source.kind),
                    holder: source.holder,
                    rounds: Some(u32::from(source.rounds)),
                    quantity: offer.quantity,
                    moves: Some(offer.moves),
                    selected: source.selected,
                    insert: offer.insert,
                }
            })
            .collect();
    }
    world
        .reload_items()
        .filter_map(|it| {
            let mut source = Source {
                id: it.id,
                kind: it.kind,
                contents: None,
                holder: None,
                rounds: None,
                quantity: 1,
                moves: None,
                selected: false,
                insert: false,
            };
            match target.task {
                Task::Store => {
                    if it.position.is_some()
                        || it.equipped && world.weapon_instance() != Some(it.id)
                        || !world.can_holster(target.id, it.id)
                    {
                        return None;
                    }
                }
                Task::FillBandolier => {
                    let room = world.bandolier_room(target.id, it.id).ok()?;
                    source.quantity = u16::try_from(room).ok()?;
                    source.rounds = world.loose_rounds(it.id).map(u32::from);
                }
                Task::InsertCell => {
                    let (level, moves) = world.tool_cell_offer(target.id, it.id)?;
                    source.rounds = Some(level);
                    source.moves = Some(moves);
                    source.insert = true;
                }
                Task::ReloadTool => {
                    let (available, qty, moves) = world.embedded_tool_offer(target.id, it.id)?;
                    source.contents = world.contents(it.id).map(|stack| stack.kind);
                    source.rounds = Some(u32::from(available));
                    source.quantity = qty;
                    source.moves = Some(moves);
                }
                Task::Refill | Task::Pour => {
                    let (from, to) = if target.task == Task::Refill {
                        (it.id, target.id)
                    } else {
                        (target.id, it.id)
                    };
                    let Outcome::Poured(liquid) = world.pour_preview(from, to) else {
                        return None;
                    };
                    source.contents = Some(liquid);
                }
                _ => return None,
            }
            Some(source)
        })
        .collect()
}

fn place(lang: Language, world: &World, id: u64) -> String {
    let Some(it) = world.instance(id) else {
        return String::new();
    };
    if let Some(at) = it.position {
        let here = world.player();
        let x = i32::from(at.x) - i32::from(here.x);
        let y = i32::from(at.y) - i32::from(here.y);
        let arrow = match (x, y) {
            (-1, -1) => "↖",
            (0, -1) => "↑",
            (1, -1) => "↗",
            (-1, 0) => "←",
            (1, 0) => "→",
            (-1, 1) => "↙",
            (0, 1) => "↓",
            (1, 1) => "↘",
            _ => "·",
        };
        format!("{} {arrow}", lang.text("지면", "Ground"))
    } else if world.weapon_instance() == Some(id) {
        lang.text("손에 들고 있음", "Wielded").to_owned()
    } else if it.equipped {
        lang.text("착용", "Worn").to_owned()
    } else {
        lang.text("소지품", "Inventory").to_owned()
    }
}

fn price(lang: Language, world: &World, moves: u32) -> String {
    let seconds = seconds(world.elapsed_cost(moves).into());
    format!("{seconds}{}", lang.text("초", "s"))
}

fn list(world: &World, menu: &PanelMenu, lang: Language, reload: bool) -> ListPanel {
    let def = if reload { &RELOAD } else { &UNLOAD };
    let mut list = ListPanel::new(def.id, lang.text(def.label.0, def.label.1));
    if let Some(pair) = menu.ejection_pair() {
        ejection::page(&mut list, lang, world, pair);
        return list;
    }
    let mut targets = targets(world, reload);
    let host = menu.pages.last().and_then(|page| host_of(page.key));
    if let Some(host) = host {
        targets.retain(|t| t.host == host);
    } else if let Some(page) = menu.pages.last() {
        if let Some(target) = targets
            .iter()
            .find(|t| t.id == page.key && t.task.needs_source())
        {
            source_page(&mut list, lang, world, menu, target);
        }
        return list;
    }
    list.empty = Some(
        if reload {
            lang.text("장전할 것이 없습니다.", "You have nothing to reload.")
        } else {
            lang.text("회수할만한 것이 없습니다.", "You have nothing to unload.")
        }
        .to_owned(),
    );
    for target in targets {
        let name = kind_name(lang, world, target.kind);
        let mut row = PanelRow::new(
            target.id,
            [
                format!("{name} #{}", target.id),
                target.capacity,
                place(lang, world, target.host),
            ],
        );
        let task = target.task.label(lang);
        let mut details = vec![task.to_owned()];
        if target.host != target.id {
            if let Some(host) = world.instance(target.host) {
                details.push(kind_name(lang, world, host.kind).to_owned());
            }
        }
        if let Some(contents) = target.contents {
            details.push(kind_name(lang, world, contents).to_owned());
        }
        if let Some(moves) = target.moves {
            details.push(price(lang, world, moves));
        }
        row.detail = details.join(" · ");
        row.terms.push(world.item_id(target.kind).to_owned());
        if menu.row.map_or(list.rows.is_empty(), |id| id == target.id) {
            list.action(
                '.',
                if target.task.needs_source() {
                    lang.text("선택", "Select")
                } else {
                    task
                },
            );
        }
        list.rows.push(row);
    }
    list
}

fn source_page(
    list: &mut ListPanel,
    lang: Language,
    world: &World,
    menu: &PanelMenu,
    target: &Target,
) {
    let task = target.task.label(lang);
    let name = kind_name(lang, world, target.kind);
    list.title = format!("{task} · {name} #{}", target.id);
    list.empty = Some(
        match target.task {
            Task::Select => lang.text("호환되는 탄약이 없습니다.", "No compatible ammunition."),
            Task::Load | Task::ReloadTool => lang.text(
                "맞는 탄약이나 탄창이 없습니다.",
                "No compatible ammunition or magazines.",
            ),
            Task::Refill | Task::Pour => {
                lang.text("옮겨 담을 수 없습니다.", "No compatible liquid transfer.")
            }
            _ => lang.text("넣을 물건이 없습니다.", "Nothing fits."),
        }
        .to_owned(),
    );
    for source in sources(world, target) {
        let Some(id) = pair(target.id, source.id) else {
            continue;
        };
        let mark = if source.selected { "* " } else { "" };
        let item = kind_name(lang, world, source.kind);
        let count = match source.rounds {
            Some(0) => lang.text("비어 있음", "Empty").to_owned(),
            Some(n) if source.insert || target.task == Task::Select => format!("×{n}"),
            Some(n) => format!("×{} / {n}", source.quantity),
            None => String::new(),
        };
        let place = source.holder.map_or_else(
            || place(lang, world, source.id),
            |kind| kind_name(lang, world, kind).to_owned(),
        );
        let mut row = PanelRow::new(id, [format!("{mark}{item} #{}", source.id), count, place]);
        row.terms.push(world.item_id(source.kind).to_owned());
        let action = match target.task {
            Task::Select if source.selected => lang.text("기본 탄약 해제", "Clear preference"),
            Task::Load if source.insert && target.contents.is_some() => {
                lang.text("탄창 교체", "Swap magazine")
            }
            Task::Load if source.insert => lang.text("탄창 삽입", "Insert magazine"),
            _ => task,
        };
        let mut details = vec![action.to_owned()];
        if let Some(inside) = source.contents {
            details.push(kind_name(lang, world, inside).to_owned());
        }
        if let Some(moves) = source.moves {
            details.push(price(lang, world, moves));
        }
        row.detail = details.join(" · ");
        if menu.row.map_or(list.rows.is_empty(), |at| at == id) {
            list.action('.', action);
            if source.quantity > 1 {
                list.action(COUNT, lang.text("수량", "Quantity"));
            }
        }
        list.rows.push(row);
    }
}

/// The sentence of BN's `reload_finish`. `single` is a loose round for a gun
/// that takes one at a time.
fn reloaded(world: &World, kind: Item, single: Option<Item>, vessel: bool) -> Message {
    let [ko, en] = [Language::Ko, Language::En].map(|language| {
        let name = kind_name(language, world, kind);
        let (words, round) = match single {
            Some(round) => (
                language.text(
                    "%1$s에 %2$s(을)를 한 발 장전했습니다.",
                    "You insert one %2$s into the %1$s.",
                ),
                kind_name(language, world, round),
            ),
            None if vessel => (
                language.text("%s에 채워넣었습니다.", "You refill the %s."),
                "",
            ),
            None => (
                language.text("%s(을)를 재장전합니다.", "You reload the %s."),
                "",
            ),
        };
        crate::translate::format_printf(words, &[name, round])
    });
    Message::new(Tone::Plain, &ko, &en)
}

fn choose(game: &mut Session, row: u64, deed: &Deed, reload: bool) -> Result<Step> {
    if reload && row >= ejection::CHOICE {
        return ejection::choose(game, row, deed);
    }
    let world = &mut game.mission.world;
    let (id, other) = if row < RADIX {
        (row, None)
    } else {
        (row / RADIX, Some(row % RADIX))
    };
    let target = targets(world, reload)
        .into_iter()
        .find(|t| t.id == id)
        .context("no such target")?;
    if other.is_none() && target.task.needs_source() {
        ensure!(*deed == Deed::Act('.'), "choose a target");
        return Ok(Step::Page(id));
    }
    ensure!(
        other.is_some() == target.task.needs_source(),
        "invalid target and source"
    );
    let source = other
        .map(|other| {
            sources(world, &target)
                .into_iter()
                .find(|s| s.id == other && pair(id, other) == Some(row))
                .context("no such source")
        })
        .transpose()?;
    let max = source.as_ref().map_or(1, |s| s.quantity);
    let quantity = match deed {
        Deed::Act('.') => None,
        Deed::Act(COUNT) if max > 1 => {
            return Ok(Step::Text {
                field: ROUNDS,
                label: ("장전할 수량", "Rounds to load"),
                text: String::new(),
                limit: 5,
            })
        }
        Deed::Text { field, text } if max > 1 && field == ROUNDS && text.len() <= 5 => {
            ensure!(text.bytes().all(|b| b.is_ascii_digit()), "invalid quantity");
            let n = text.parse::<u16>()?;
            ensure!(
                (1..=max).contains(&n),
                "quantity outside the available range"
            );
            Some(n)
        }
        _ => bail!("no such choice"),
    };
    let before = world.elapsed_moves();
    let one = world
        .item_definition(target.kind)
        .is_some_and(|def| def.kind == "GUN" && def.flags.contains("RELOAD_ONE"));
    let single = source.as_ref().filter(|s| one && !s.insert).map(|s| s.kind);
    let mut selected = false;
    match target.task {
        Task::Select | Task::Load => {
            let source = other.context("choose ammunition")?;
            world.reload_selected(id, source, quantity)?;
            selected = world.preferred_ammo(id) == Some(source);
        }
        Task::Store => {
            world.holster_item(id, other.context("choose an item")?)?;
        }
        Task::FillBandolier => {
            world.load_bandolier(id, other.context("choose a pack")?, quantity.unwrap_or(max))?;
        }
        Task::InsertCell => {
            world.load_tool_cell(id, other.context("choose a cell")?)?;
        }
        Task::ReloadTool => {
            world.reload_embedded_tool(id, other.context("choose ammo or fuel")?, quantity)?;
        }
        Task::RemoveCell => {
            world.unload_tool_cell(id)?;
        }
        Task::Eject | Task::Empty => {
            if world.nested(id).next().is_some() {
                world.empty_container(id)?;
            } else {
                world.unload_selected(id)?;
            }
        }
        Task::Refill | Task::Pour => {
            let vessel = other.context("choose another vessel")?;
            let (from, to) = if target.task == Task::Refill {
                (vessel, id)
            } else {
                (id, vessel)
            };
            game.mission.apply(Action::Pour { from, to });
            ensure!(
                matches!(game.mission.last, Some((Outcome::Poured(_), _))),
                "cannot pour this liquid"
            );
            if target.task == Task::Refill {
                game.tell(reloaded(&game.mission.world, target.kind, None, true));
            }
            return Ok(Step::Then(After::Map));
        }
    }
    if matches!(
        target.task,
        Task::Load | Task::InsertCell | Task::ReloadTool
    ) && !selected
    {
        let message = reloaded(world, target.kind, single, false);
        game.tell(message);
        return Ok(Step::Then(After::Map));
    }
    let elapsed = seconds(world.elapsed_moves() - before);
    let ko = kind_name(Language::Ko, world, target.kind);
    let en = kind_name(Language::En, world, target.kind);
    let (ko, en) = match target.task {
        Task::Select if selected => (
            format!("{ko} 기본 탄약을 선택했습니다."),
            format!("Selected default ammo for {en}."),
        ),
        Task::Select => (
            format!("{ko} 기본 탄약을 해제했습니다."),
            format!("Cleared ammo preferences for {en}."),
        ),
        Task::Store => (
            format!("{ko}에 넣었습니다 ({elapsed}초)."),
            format!("You stow the item in your {en} ({elapsed}s)."),
        ),
        Task::Load | Task::FillBandolier | Task::InsertCell | Task::ReloadTool => (
            format!("{ko} 장전 완료 ({elapsed}초)."),
            format!("You reload your {en} ({elapsed}s)."),
        ),
        _ => (
            format!("{ko}에서 꺼냈습니다 ({elapsed}초)."),
            format!("You unload your {en} ({elapsed}s)."),
        ),
    };
    game.tell(Message::new(Tone::Plain, &ko, &en));
    Ok(Step::Then(After::Map))
}

impl Session<'_> {
    /// BN `reload_item` and `unload` after the choice of the item. Only a
    /// choice that is left opens a menu: a part, the ammunition or a vessel.
    pub(in crate::controls) fn reload_target(&mut self, host: u64, reload: bool) -> Result<()> {
        let def = if reload { &RELOAD } else { &UNLOAD };
        let world = &self.mission.world;
        let mut found = targets(world, reload);
        found.retain(|t| t.host == host);
        let [target] = found.as_slice() else {
            ensure!(!found.is_empty(), "no such target");
            self.open_panel(def.id)?;
            self.panel.pages.push(Page {
                key: HOST | host,
                row: NO_ROW,
            });
            return Ok(());
        };
        let mut row = target.id;
        if target.task == Task::Load {
            match sources(world, target).as_slice() {
                [] => {
                    let ko = kind_name(Language::Ko, world, target.kind);
                    let en = kind_name(Language::En, world, target.kind);
                    let message = Message::new(
                        Tone::Plain,
                        &format!("{ko}에 넣을 탄약이나 탄창이 없습니다!"),
                        &format!("You don't have any ammunition to reload your {en}!"),
                    );
                    self.cancel();
                    self.tell(message);
                    return Ok(());
                }
                [only] => {
                    row = pair(target.id, only.id).context("no such source")?;
                    if self.ask_to_eject(row)? {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        self.begin(def.id, row, Deed::Act('.'))
    }
}

impl PanelMenu {
    /// Esc leaves the menu that followed the choice of an item, as in BN.
    /// The first list of this panel only stands behind it.
    pub(in crate::controls) fn follows_item_choice(&self) -> bool {
        match self.pages.as_slice() {
            [_] if self.id == RELOAD.id || self.id == UNLOAD.id => true,
            [page] => self.id == uses::PANEL.id && uses::page_item(page.key).is_some(),
            _ => false,
        }
    }

    /// Do not resume a quantity prompt on a different gun or pack, even if
    /// both items have the same translated names.
    pub(in crate::controls) fn valid_ammo_view(&self, game: &Session) -> bool {
        if self.id != RELOAD.id && self.id != UNLOAD.id {
            return true;
        }
        if self.cursor.is_some() {
            return false;
        }
        let world = &game.mission.world;
        let edit = self.edit.as_ref().filter(|edit| !edit.is_filter());
        if let Some(pair) = self.ejection_pair() {
            return edit.is_none() && ejection::valid(self, world, pair);
        }
        let targets = targets(world, self.id == RELOAD.id);
        let (host, pages) = match self.pages.as_slice() {
            [first, rest @ ..] if host_of(first.key).is_some() => (host_of(first.key), rest),
            pages => (None, pages),
        };
        let mut targets = targets;
        targets.retain(|t| host.map_or(true, |host| t.host == host));
        if host.is_some() && targets.is_empty() {
            return false;
        }
        match pages {
            [] => {
                edit.is_none()
                    && self
                        .row
                        .map_or(true, |id| targets.iter().any(|t| t.id == id))
            }
            [page] if page.row == page.key => {
                let Some(target) = targets
                    .iter()
                    .find(|t| t.id == page.key && t.task.needs_source())
                else {
                    return false;
                };
                let Some(row) = self.row else {
                    return edit.is_none();
                };
                sources(world, target).iter().any(|s| {
                    pair(target.id, s.id) == Some(row)
                        && edit.map_or(true, |e| {
                            s.quantity > 1 && e.field == ROUNDS && e.limit == 5
                        })
                })
            }
            _ => false,
        }
    }
}
