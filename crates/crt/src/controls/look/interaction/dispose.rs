//! BN `Character::dispose_item` and `handle_all_liquid` for an open vessel
//! in the hands: what to do with the vessel, then where its drink goes. BN
//! asks again until the vessel is empty.
//!
//! The questions are free and share the short menus of the examine key. Each
//! pour is a record of its own. What the player wanted at first, such as
//! another weapon, follows as the same command as ever, so an old record of
//! that command still spills the drink at the feet.
use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    Action, Direction, Item, LiquidStack, Outcome, PickupGear, Point, PouredOut, World,
};
use serde::{Deserialize, Serialize};

use super::{
    examine::{option, query_yn},
    liquid::numbered,
    Deed, Language, ListPanel, PanelDef, PanelMenu, PanelRow, Session, Step, EXAMINE,
};
use crate::{
    controls::{gear, items::asks_before_eating, panels::Edit, uses, Mode, VehicleMenu},
    messages::Message,
    translate::format_printf,
    view::{gear::kind_name, marks::Tone, View},
};

const STORE: u64 = (1 << 51) + 60;
const DROP: u64 = STORE + 1;
const WEAR: u64 = STORE + 2;
const CONSUME: u64 = STORE + 3;
const CONTAINER: u64 = STORE + 4;
const GROUND: u64 = STORE + 5;
const SOME: u64 = STORE + 6;
const YES: u64 = STORE + 7;
const NO: u64 = STORE + 8;
const DRAW: u64 = STORE + 9;
const WIELD: u64 = STORE + 30;
/// The place of a worn holster among those that take the item follows.
const HOLSTER: u64 = STORE + 40;
/// The digit of a direction follows.
const SQUARE: u64 = STORE + 10;
const KEG: u64 = STORE + 20;
/// The number of a vehicle or of a container follows.
const VEHICLE: u64 = (1 << 51) + (1 << 50);
const TANKS: u64 = VEHICLE + (1 << 40);
const VESSEL: u64 = 1 << 52;

/// The text field for a part of the drink.
const AMOUNT: &str = "pour-amount";

/// Where a pour goes, as the record names it.
const INTO: &str = "container";
const ONTO: &str = "ground";
const TANK: &str = "vehicle";
const CASK: &str = "keg";

const SQUARES: [(char, Option<Direction>, &str, &str); 9] = [
    ('8', Some(Direction::North), "북쪽", "north"),
    ('9', Some(Direction::NorthEast), "북동쪽", "northeast"),
    ('6', Some(Direction::East), "동쪽", "east"),
    ('3', Some(Direction::SouthEast), "남동쪽", "southeast"),
    ('2', Some(Direction::South), "남쪽", "south"),
    ('1', Some(Direction::SouthWest), "남서쪽", "southwest"),
    ('4', Some(Direction::West), "서쪽", "west"),
    ('7', Some(Direction::NorthWest), "북서쪽", "northwest"),
    ('5', None, "발밑", "here"),
];

/// Records where the drink of the vessel in the hands went. The row is the
/// vessel. It is no list of its own.
pub(crate) const POUR_OUT: PanelDef = PanelDef {
    id: "pour-out",
    key: None,
    label: ("내용물 비우기", "Pour out"),
    available: |game| {
        !game.mission.phase.finished() && game.mission.world.held_open_drink().is_some()
    },
    open: |_| Step::Free,
    content: |_, _, _| ListPanel::new(POUR_OUT.id, ""),
    choose: pour,
};

/// What the player wanted when the vessel came in the way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Next {
    /// Put the vessel itself away, or take this carried item in its place.
    Gear(u64),
    /// Take this garment, or a thing in reach, in hand in its place.
    Hold(u64),
    /// Draw from a holster: the row of the use menu.
    Draw(String, u64),
    /// Hold this item of the pickup list.
    Pickup(u64),
    /// Hold this bag and take these amounts of the things around it along.
    PickupGroup(u64, Vec<(u64, u32)>),
    /// Hold this whole pile of so many charges.
    PickupPile(u64, u32),
}

impl Next {
    /// What a row of the pickup list brings into the hands.
    pub(in crate::controls) fn listed(id: u64, units: Option<u32>, things: &[(u64, u32)]) -> Self {
        if let Some(amount) = units {
            if things.is_empty() {
                return Self::PickupPile(id, amount);
            }
        }
        if things.is_empty() {
            Self::Pickup(id)
        } else {
            Self::PickupGroup(id, things.to_vec())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    /// BN `avatar_action::wield` asks about a holster that holds something.
    /// Here the vessel is that holster, which is not in the hands.
    Holster,
    Vessel,
    /// Any other item in the hands, when the bag has no room for it.
    Held,
    Drink,
    /// The meal has a warning.
    Warning,
    Containers,
    /// The tank of this vehicle, when more than one takes the drink.
    Tanks(u32),
    /// The square, for this many charges or for all.
    Squares(Option<u16>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Disposal {
    vessel: u64,
    stage: Stage,
    next: Next,
}

fn square(world: &World, key: char) -> Option<Point> {
    let (_, dir, ..) = SQUARES.into_iter().find(|s| s.0 == key)?;
    let here = world.player();
    let at = dir.map_or(Some(here), |dir| here.neighbor(dir))?;
    world.map().at(at).map(|_| at)
}

/// The place of a square of a keg in [`SQUARES`].
fn digit(world: &World, at: Point) -> Option<(char, &'static str, &'static str)> {
    let (key, _, ko, en) = SQUARES
        .into_iter()
        .find(|s| square(world, s.0) == Some(at))?;
    Some((key, ko, en))
}

/// BN `item::display_name` of the drink.
fn drink_name(world: &World, stack: LiquidStack, lang: Language) -> String {
    format!("{} ({})", kind_name(lang, world, stack.kind), stack.charges)
}

fn vessel_name(game: &Session, id: u64, lang: Language) -> String {
    let view = View {
        language: lang,
        color: false,
    };
    let it = game.mission.world.instance(id);
    it.map_or_else(String::new, |it| view.line_name(&game.mission, it))
}

/// The parts of this vehicle that take the drink.
fn tanks(world: &World, vehicle: u32, vessel: u64) -> Vec<usize> {
    let options = world.vehicle_tank_options(vehicle).into_iter();
    options
        .filter(|o| !o.drain && o.item == vessel)
        .map(|o| o.part)
        .collect()
}

/// The vehicles in reach with a tank for the drink.
fn tankers(world: &World, vessel: u64) -> Vec<u32> {
    let near = VehicleMenu::nearby(world).into_iter().map(|v| v.id);
    near.filter(|&id| !tanks(world, id, vessel).is_empty())
        .collect()
}

fn menu_words(words: (&str, &str), names: impl Fn(Language) -> Vec<String>) -> Message {
    let [ko, en] = [Language::Ko, Language::En].map(|lang| {
        let names = names(lang);
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        format_printf(lang.text(words.0, words.1), &names)
    });
    Message::new(Tone::Plain, &ko, &en)
}

impl Disposal {
    /// A saved question must still be about the vessel in the hands.
    pub(super) fn valid(&self, game: &Session, menu: &PanelMenu) -> bool {
        let world = &game.mission.world;
        let next = match &self.next {
            Next::Hold(id) if world.reach_square(*id).is_some() => {
                world.in_wave(crt_core::gates::ITEMS_HAND_REACH)
            }
            Next::Gear(id) | Next::Hold(id) => {
                world.instance(*id).is_some_and(|it| it.position.is_none())
            }
            Next::Draw(_, row) => draws(*row),
            Next::Pickup(id) | Next::PickupGroup(id, _) => {
                world.pickup_problem(*id).is_some()
                    || world.in_wave(crt_core::gates::ITEMS_HAND_REACH)
                        && world.reach_square(*id).is_some()
            }
            Next::PickupPile(id, units) => {
                world.in_wave(crt_core::gates::ITEMS_HAND_REACH)
                    && world.reach_square(*id).is_some()
                    && world.takes_as_pile(*id, *units)
            }
        };
        if self.stage == Stage::Holster {
            let asked = matches!(self.next, Next::Gear(id) | Next::Hold(id) if id == self.vessel);
            return next
                && asked
                && menu.edit.is_none()
                && world.offered_draw(self.vessel).is_some();
        }
        if self.stage == Stage::Held {
            return next && menu.edit.is_none() && world.weapon_instance() == Some(self.vessel);
        }
        let held = world.held_open_drink();
        next && held.is_some_and(|(id, stack)| {
            id == self.vessel
                && match self.stage {
                    Stage::Squares(Some(n)) => (1..=stack.charges).contains(&n),
                    Stage::Tanks(id) => tanks(world, id, self.vessel).len() > 1,
                    _ => true,
                }
        }) && menu.edit.as_ref().map_or(true, |edit| {
            edit.is_filter() || edit.field == AMOUNT && self.stage == Stage::Drink
        })
    }
}

impl Disposal {
    /// The list that must be open to this game for the question to stand.
    pub(in crate::controls) fn panel(&self) -> &'static str {
        match self.stage {
            Stage::Holster => uses::PANEL.id,
            // It stands over the map, in any campaign.
            Stage::Held => EXAMINE.id,
            _ => POUR_OUT.id,
        }
    }
}

fn takes(change: Outcome) -> bool {
    matches!(change, Outcome::Wielded(_))
}

fn draws(row: u64) -> bool {
    gear::Choice::read(row).is_some_and(|choice| choice.verb == gear::Verb::Draw)
}

fn stop_wielding(game: &Session, held: u64, lang: Language) -> String {
    let words = lang.text("%s(을)를 내려놓습니까?", "Stop wielding %s?");
    format_printf(words, &[&vessel_name(game, held, lang)])
}

/// The moves of each answer. One without them is not possible.
fn price(world: &World, list: &mut ListPanel, costs: &[Option<u32>], lang: Language) {
    for (row, cost) in list.rows.iter_mut().zip(costs) {
        row.enabled = cost.is_some();
        let cost = cost.map(|moves| {
            let time = crate::view::seconds(world.elapsed_cost(moves).into());
            format!("{time}{} ({moves})", lang.text("초", "s"))
        });
        row.cells.push(cost.unwrap_or_default());
    }
}

/// The answers of BN `Character::dispose_item`, in their order. The bag is
/// full here, so the first one is gray.
fn dispose_held(game: &Session, disposal: &Disposal, list: &mut ListPanel, lang: Language) {
    let world = &game.mission.world;
    let held = disposal.vessel;
    let tr = |ko, en| lang.text(ko, en);
    list.title = stop_wielding(game, held, lang);
    let (store, wear) = match world.stow_spills(held) {
        true => (
            tr(
                "내용물을 비우고 소지품에 넣기",
                "Spill contents and store in inventory",
            ),
            tr("내용물을 비우고 장비하기", "Spill contents and wear item"),
        ),
        false => (
            tr("소지품에 넣기", "Store in inventory"),
            tr("착용하기", "Wear item"),
        ),
    };
    option(list, STORE, '1', store);
    option(list, DROP, '2', tr("물건 버리기", "Drop item"));
    option(list, WEAR, '3', wear);
    let worn = matches!(world.wear_change(held), Outcome::Worn(_));
    let mut costs = vec![
        None,
        drop_cost(world, held),
        world
            .disposal_moves(PickupGear::WearAndWield)
            .filter(|_| worn),
    ];
    for (row, holster) in (HOLSTER..).zip(world.worn_holsters_for(held)) {
        let name = vessel_name(game, holster, lang);
        let words = tr("%s에 넣기", "Store in %s");
        auto(list, row, &format_printf(words, &[&name]));
        costs.push(world.disposal_moves(PickupGear::HolsterAndWield(holster)));
    }
    price(world, list, &costs, lang);
}

pub(super) fn list(game: &Session, disposal: &Disposal, lang: Language) -> ListPanel {
    let world = &game.mission.world;
    let tr = |ko, en| lang.text(ko, en);
    let mut list = ListPanel::new(EXAMINE.id, "");
    if disposal.stage == Stage::Holster {
        let holster = disposal.vessel;
        if let Some(inside) = world.offered_draw(holster) {
            let words = tr("%2$s에서 %1$s(을)를 꺼냅니까?", "Draw %1$s from %2$s?");
            let host = world
                .instance(holster)
                .or_else(|| world.cargo_item(holster));
            let host = host.map_or("", |it| kind_name(lang, world, it.kind));
            list.title = format_printf(words, &[kind_name(lang, world, inside.kind), host]);
            query_yn(&mut list, DRAW, WIELD, lang);
        }
        list.action('.', tr("선택", "Select"));
        return list;
    }
    if disposal.stage == Stage::Held {
        dispose_held(game, disposal, &mut list, lang);
        list.action('.', tr("선택", "Select"));
        return list;
    }
    let Some((vessel, stack)) = world.held_open_drink() else {
        return list;
    };
    let drink = drink_name(world, stack, lang);
    match disposal.stage {
        Stage::Holster | Stage::Held => {}
        Stage::Vessel => {
            list.title = stop_wielding(game, vessel, lang);
            let store = tr(
                "내용물을 비우고 소지품에 넣기",
                "Spill contents and store in inventory",
            );
            option(&mut list, STORE, '1', store);
            option(&mut list, DROP, '2', tr("물건 버리기", "Drop item"));
            let wear = tr("내용물을 비우고 장비하기", "Spill contents and wear item");
            option(&mut list, WEAR, '3', wear);
            let costs = [
                store_cost(world, vessel, &disposal.next),
                drop_cost(world, vessel),
                None,
            ];
            price(world, &mut list, &costs, lang);
        }
        Stage::Drink => {
            let words = tr("%1$s(으)로 무엇을 합니까?", "What to do with the %1$s?");
            list.title = format_printf(words, &[&drink]);
            if world.consume_cost(vessel).is_some() {
                option(&mut list, CONSUME, 'e', tr("먹는다", "Consume it"));
            }
            let container = tr("보관용기에 따르기", "Pour into a container");
            option(&mut list, CONTAINER, 'c', container);
            for id in tankers(world, vessel) {
                let name = world
                    .vehicle(id)
                    .map_or_else(Default::default, |v| lang.vehicle_name(world, v));
                let words = tr("주변 차량 %s 채우기", "Fill nearby vehicle %s");
                auto(
                    &mut list,
                    VEHICLE + u64::from(id),
                    &format_printf(words, &[&*name]),
                );
            }
            for at in world.pour_out_kegs() {
                let Some((key, ko, en)) = digit(world, at) else {
                    continue;
                };
                let words = tr("주변의 통에 (%s) 붓기", "Pour into an adjacent keg (%s)");
                let row = KEG + u64::from(key.to_digit(10).unwrap_or_default());
                auto(&mut list, row, &format_printf(words, &[tr(ko, en)]));
            }
            option(
                &mut list,
                GROUND,
                'g',
                tr("바닥에 붓기", "Pour on the ground"),
            );
            if stack.charges > 1 {
                let some = tr("바닥에 약간 붓기", "Pour some on the ground");
                option(&mut list, SOME, 'G', some);
            }
        }
        Stage::Warning => {
            let view = View {
                language: lang,
                color: false,
            };
            if let Some((title, reasons)) = view.meal_words(game, vessel) {
                list.title = format!("{} {title}", reasons.join(" "));
            }
            query_yn(&mut list, YES, NO, lang);
        }
        Stage::Containers => {
            let words = tr("%s(을)를 넣을 물품 선택", "Container for %s");
            list.title = format_printf(words, &[&drink]);
            for id in world.pour_out_vessels() {
                let full = world.contents(id).map_or(0, |s| s.charges);
                let room = full.saturating_add(world.remaining_charges(id, stack.kind));
                let name = vessel_name(game, id, lang);
                numbered(&mut list, VESSEL + id, &format!("{name} ({full}/{room})"));
            }
        }
        Stage::Tanks(id) => {
            let def = world.item_definition(stack.kind);
            let litres = def.map_or(0.0, |def| {
                let ml = f64::from(stack.charges) * def.volume_ml as f64;
                (ml / f64::from(def.stack_size) / 100.0).ceil() / 10.0
            });
            let words = tr(
                "%1$sL %2$s 대상 탱크 선택",
                "Select target tank for %1$sL %2$s",
            );
            let name = kind_name(lang, world, stack.kind);
            list.title = format_printf(words, &[&format!("{litres:.1}"), name]);
            let parts = world.vehicle(id).map_or(&[][..], |v| &v.parts);
            for part in tanks(world, id, vessel) {
                let tank = &parts[part];
                let name = lang.vehicle_part_name(world, &tank.part);
                auto(&mut list, TANKS + part as u64, name);
                let held = tank.fuel.as_deref().filter(|_| tank.charges > 0);
                let held = held.and_then(|fuel| world.map().catalog().item_kind(fuel));
                if let (Some(kind), Some(row)) = (held, list.rows.last_mut()) {
                    let held = kind_name(lang, world, kind);
                    row.cells.push(format!("{held} ({})", tank.charges));
                }
            }
        }
        Stage::Squares(amount) => {
            let charges = amount.unwrap_or(stack.charges);
            let drink = drink_name(world, LiquidStack { charges, ..stack }, lang);
            let words = tr("%s(을)를 어디에 쏟아버립니까?", "Pour %s where?");
            list.title = format_printf(words, &[&drink]);
            for (key, _, ko, en) in SQUARES {
                if square(world, key).is_some() {
                    let row = SQUARE + u64::from(key.to_digit(10).unwrap_or_default());
                    option(&mut list, row, key, tr(ko, en));
                }
            }
        }
    }
    list.action('.', tr("선택", "Select"));
    list
}

/// BN `MENU_AUTOASSIGN`: the first free digit.
fn auto(list: &mut ListPanel, row: u64, text: &str) {
    let used = |key| list.rows.iter().any(|r| r.shortcut == Some(key));
    match "1234567890".chars().find(|&key| !used(key)) {
        Some(key) => option(list, row, key, text),
        None => list.rows.push(PanelRow::new(row, [text])),
    }
}

/// The moves that putting the vessel in the bag adds to what follows. `None`
/// without room for it.
fn store_cost(world: &World, vessel: u64, next: &Next) -> Option<u32> {
    if !matches!(world.gear_change(vessel), Outcome::Stowed(_)) {
        return None;
    }
    match next {
        Next::Gear(_) | Next::Hold(_) if world.in_wave(crt_core::gates::ITEMS_WIELD_ANY) => {
            world.handling_cost(vessel)
        }
        // The change of one item for another has one price.
        Next::Hold(_) => Some(0),
        Next::Gear(id) if *id != vessel => Some(0),
        Next::Gear(_) => Some(crt_core::MOVES_PER_TURN),
        Next::Draw(..) | Next::Pickup(_) | Next::PickupGroup(..) | Next::PickupPile(..) => {
            world.handling_cost(vessel)
        }
    }
}

fn drop_cost(world: &World, vessel: u64) -> Option<u32> {
    let count = world.instance(vessel)?.count;
    let cost = world.drop_cost(vessel, count).ok()?;
    world.can_drop_at(world.player()).then_some(cost)
}

/// Perform one recorded pour.
fn pour(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let Deed::Text { field, text } = deed else {
        bail!("choose where the drink goes");
    };
    let world = &mut game.mission.world;
    let held = world.held_open_drink();
    let (vessel, stack) = held.filter(|h| h.0 == row).context("no such drink")?;
    let left = |out: PouredOut| out.left > 0;
    let mut message = match field.as_str() {
        INTO => {
            let to = text.parse()?;
            let rest = left(world.pour_out_into(to)?);
            let world = &game.mission.world;
            let words = (
                "%1$s(을)를 %2$s에 부었습니다.",
                "You pour %1$s into the %2$s.",
            );
            let into = world.instance(to).context("the container is gone")?.kind;
            (named(world, words, stack, Some(into)), rest)
        }
        CASK => {
            let key = text.parse()?;
            let at = square(world, key).context("no such square")?;
            let rest = left(world.pour_out_into_keg(at)?);
            let words = (
                "%1$s(을)를 %2$s에 부었습니다.",
                "You pour %1$s into the %2$s.",
            );
            (at_place(&game.mission.world, words, at, Some(stack)), rest)
        }
        TANK => {
            // The part is only named when there was a choice.
            let mut words = text.split(' ');
            let id: u32 = words.next().unwrap_or_default().parse()?;
            let chosen: Option<usize> = words.next().map(str::parse).transpose()?;
            ensure!(words.next().is_none(), "invalid pour");
            let near = tankers(world, vessel).contains(&id);
            let options = world.vehicle_tank_options(id).into_iter();
            let fill = options
                .filter(|_| near)
                .filter(|o| chosen.map_or(true, |part| o.part == part))
                .find(|o| !o.drain && o.item == vessel)
                .context("no tank")?;
            let (part, amount) = (fill.part, fill.available);
            world.vehicle_tank_action(id, fill, amount)?;
            let world = &game.mission.world;
            let v = world.vehicle(id).context("the vehicle is gone")?;
            let part = v.parts.get(part).map(|p| p.part.as_str()).unwrap_or("");
            let words = (
                "%1$s의 %2$s에 %3$s(을)를 채웠습니다.",
                "You refill the %1$s's %2$s with %3$s.",
            );
            let message = menu_words(words, |lang| {
                vec![
                    lang.vehicle_name(world, v).into_owned(),
                    lang.vehicle_part_name(world, part).to_owned(),
                    kind_name(lang, world, stack.kind).to_owned(),
                ]
            });
            (message, amount < stack.charges)
        }
        ONTO => {
            let mut words = text.split(' ');
            let key = words.next().unwrap_or_default().parse()?;
            let amount = words.next().map_or(Ok(u16::MAX), str::parse)?;
            ensure!(words.next().is_none(), "invalid pour");
            let at = square(world, key).context("no such square")?;
            world.pour_out_on(at, amount)?;
            let words = (
                "%1$s(을)를 바닥에 부었습니다.",
                "You pour %1$s onto the ground.",
            );
            (named(&game.mission.world, words, stack, None), false)
        }
        _ => bail!("no such place for the drink"),
    };
    if message.1 {
        let [ko, en] = [Language::Ko, Language::En].map(|lang| {
            let more = lang.text("아직 뭔가 남아있습니다!", "There's some left over!");
            format!("{} {more}", message.0.text(lang))
        });
        message.0 = Message::new(Tone::Plain, &ko, &en);
    }
    game.tell(message.0);
    Ok(Step::Changed)
}

fn named(world: &World, words: (&str, &str), stack: LiquidStack, into: Option<Item>) -> Message {
    menu_words(words, |lang| {
        [Some(stack.kind), into]
            .into_iter()
            .flatten()
            .map(|kind| kind_name(lang, world, kind).to_owned())
            .collect()
    })
}

/// Words with the drink, if any, and the furniture of a square.
fn at_place(world: &World, words: (&str, &str), at: Point, stack: Option<LiquidStack>) -> Message {
    let furniture = world.map().at(at).and_then(|cell| cell.furniture);
    menu_words(words, |lang| {
        let drink = stack.map(|s| kind_name(lang, world, s.kind).to_owned());
        let place = furniture.map(|def| match lang.korean() {
            true => Language::scenario_korean_tile_name(def).to_string(),
            false => Language::En.terrain_or_furniture_name(def).to_string(),
        });
        drink.into_iter().chain(place).collect()
    })
}

impl Session<'_> {
    /// Ask where the open vessel in the hands and its drink go. False when
    /// nothing is in the way of `next`.
    pub(in crate::controls) fn ask_to_dispose(&mut self, next: Next) -> bool {
        let held = self.mission.world.held_open_drink();
        let Some((vessel, _)) = held.filter(|_| !self.mission.phase.finished()) else {
            return false;
        };
        self.cancel();
        self.mode = Mode::Panel;
        self.panel = PanelMenu {
            id: EXAMINE.id.into(),
            dispose: Some(Box::new(Disposal {
                vessel,
                stage: Stage::Vessel,
                next,
            })),
            ..Default::default()
        };
        self.dispose_stage(Stage::Vessel);
        true
    }

    /// Taking `id` in hand, or away, puts the vessel in the hands away.
    pub(in crate::controls) fn ask_before_gear(&mut self, id: u64) -> bool {
        let world = &self.mission.world;
        let change = world.gear_change(id);
        let changes = self.changes_hands(id, change);
        changes && self.ask_to_dispose(Next::Gear(id))
            || changes && change == Outcome::NoStorage && self.ask_without_room(Next::Gear(id))
            || takes(change) && self.ask_to_draw(id, Next::Gear(id))
    }

    /// The same for a garment that the hands take.
    pub(in crate::controls) fn ask_before_wield(&mut self, id: u64) -> bool {
        let world = &self.mission.world;
        let change = world.wield_change(id);
        self.changes_hands(id, change) && self.ask_to_dispose(Next::Hold(id))
            || change == Outcome::NoStorage && self.ask_without_room(Next::Hold(id))
            || (takes(change) || change == Outcome::NoStorage)
                && self.ask_to_draw(id, Next::Hold(id))
    }

    /// BN `Character::unwield` asks where the item in the hands goes. Here it
    /// goes into the bag unasked, so only a full bag needs the question.
    pub(in crate::controls) fn ask_without_room(&mut self, next: Next) -> bool {
        let world = &self.mission.world;
        let held = world.weapon_instance().and_then(|id| world.instance(id));
        let Some(held) = held.filter(|_| world.can_dispose_of_weapon()) else {
            return false;
        };
        self.cancel();
        self.mode = Mode::Panel;
        self.panel = PanelMenu {
            id: EXAMINE.id.into(),
            dispose: Some(Box::new(Disposal {
                vessel: held.id,
                stage: Stage::Held,
                next,
            })),
            row: Some(DROP),
            ..Default::default()
        };
        true
    }

    /// Ask whether to draw from the holster `id` before the hands take it.
    pub(in crate::controls) fn ask_to_draw(&mut self, id: u64, next: Next) -> bool {
        let world = &self.mission.world;
        // The list of uses holds the command that draws.
        if !(uses::PANEL.available)(self) || world.offered_draw(id).is_none() {
            return false;
        }
        self.cancel();
        self.mode = Mode::Panel;
        self.panel = PanelMenu {
            id: EXAMINE.id.into(),
            dispose: Some(Box::new(Disposal {
                vessel: id,
                stage: Stage::Holster,
                next,
            })),
            ..Default::default()
        };
        true
    }

    /// BN `invoke_item`: a holster that is full of one thing gives it at once.
    /// Any other opens its menu. One that is not carried has none here.
    fn draw_first(&mut self, holster: u64) -> Result<()> {
        let world = &self.mission.world;
        let inside = world.offered_draw(holster).context("nothing to draw")?;
        let spec = world.holster_spec(holster).context("not a holster")?;
        let count = world.nested(holster).filter(|n| n.depth == 1).count();
        let near = world.reach_square(holster).is_some();
        self.cancel();
        if !near && (count > 1 || count < spec.multi) {
            return self.activate_item(holster);
        }
        let row = gear::Choice {
            verb: gear::Verb::Draw,
            host: holster,
            other: inside.id,
            extra: 0,
        };
        let row = row.row().context("unaddressable holster")?;
        self.apply_once(row)
    }

    fn changes_hands(&self, id: u64, change: Outcome) -> bool {
        let world = &self.mission.world;
        match change {
            Outcome::Wielded(_) | Outcome::Stowed(_) => true,
            // BN offers to drop the old one when the bag is full.
            Outcome::NoStorage => {
                let held = |it: crt_core::ItemInstance| {
                    world.grip_stats(it.kind).is_some() && !world.goes_on_body(it.kind)
                };
                world.weapon_instance() == Some(id)
                    || world
                        .instance(id)
                        .is_some_and(|it| (!it.equipped || world.has_sling(id)) && held(it))
            }
            _ => false,
        }
    }

    /// The same for a key of the map that stands for a kind of gear.
    pub(in crate::controls) fn ask_before_shortcut(&mut self, item: Item) -> bool {
        let id = self.mission.world.shortcut_id(item);
        id.is_ok_and(|id| self.ask_before_gear(id))
    }

    /// Drawing from a holster puts the vessel in the hands away.
    pub(in crate::controls) fn spills_to_draw(&self, row: u64) -> bool {
        draws(row) && self.mission.world.held_open_drink().is_some()
    }

    fn dispose_stage(&mut self, stage: Stage) {
        let world = &self.mission.world;
        // BN starts on the ground for a rotten drink, and on the first
        // choice that is possible for the vessel.
        let row = world.held_open_drink().and_then(|(vessel, _)| match stage {
            Stage::Drink => {
                let food = world.food(vessel)?;
                (food.freshness == crt_core::Freshness::Rotten).then_some(GROUND)
            }
            Stage::Vessel => {
                let next = &self.panel.dispose.as_ref()?.next;
                store_cost(world, vessel, next).is_none().then_some(DROP)
            }
            _ => None,
        });
        if let Some(disposal) = &mut self.panel.dispose {
            disposal.stage = stage;
        }
        self.panel.row = row;
        self.panel.filter.clear();
        self.panel.edit = None;
        self.panel.read = 0;
    }

    fn never_mind(&mut self) {
        self.observe_message(Message::new(
            Tone::Plain,
            "아무것도 하지 않습니다.",
            "Never mind.",
        ));
    }

    /// Esc leaves the first question with the vessel in the hands. After it
    /// BN asks until the drink is gone. Only a survivor with no ground in
    /// reach may keep it.
    pub(in crate::controls) fn leave_disposal(&mut self) -> Result<()> {
        let world = &self.mission.world;
        let stage = self.panel.dispose.as_ref().map(|d| d.stage);
        let open = |at| world.can_drop_at(at);
        let ground = SQUARES.iter().any(|s| square(world, s.0).is_some_and(open));
        match stage {
            Some(Stage::Drink) if !ground => self.cancel(),
            // BN takes Esc for no.
            Some(Stage::Holster) => return self.take_holster(),
            None | Some(Stage::Vessel | Stage::Held) => self.cancel(),
            Some(Stage::Warning) => self.dispose_stage(Stage::Drink),
            Some(_) => {
                self.never_mind();
                self.dispose_stage(Stage::Drink);
            }
        }
        Ok(())
    }

    /// The answer no: the hands take the holster with what is in it.
    fn take_holster(&mut self) -> Result<()> {
        let disposal = self.panel.dispose.take().context("no holster")?;
        let id = disposal.vessel;
        self.cancel();
        if self.mission.world.reach_square(id).is_some() {
            return self.reach_for(id, PickupGear::Hold).map(|_| ());
        }
        self.take_carried(disposal.next)
    }

    /// The command that the player gave before the question.
    fn take_carried(&mut self, next: Next) -> Result<()> {
        let (id, key, action) = match next {
            Next::Gear(id) => (id, 'e', Action::ToggleInstance(id)),
            Next::Hold(id) => (id, 'x', Action::Wield(id)),
            _ => bail!("nothing to take in hand"),
        };
        self.mode = Mode::Carried;
        self.menu.id = Some(id);
        self.request_item(key, action)?;
        self.settle().map(|_| ())
    }

    pub(super) fn dispose_choice(&mut self, row: u64, action: char) -> Result<()> {
        let disposal = self.panel.dispose.as_deref().context("no vessel")?.clone();
        let list = self::list(self, &disposal, Language::En);
        let choice = list
            .rows
            .iter()
            .find(|r| match action {
                '.' => r.id == row,
                key => r.shortcut == Some(key),
            })
            .context("this choice is gone")?;
        ensure!(choice.enabled, "this row cannot be chosen now");
        let row = choice.id;
        let vessel = disposal.vessel;
        let world = &self.mission.world;
        match row {
            DRAW => return self.draw_first(vessel),
            WIELD => return self.take_holster(),
            STORE => self.dispose_stage(Stage::Drink),
            DROP => return self.dispose_drop(disposal),
            WEAR => return self.dispose_wear(disposal),
            _ if disposal.stage == Stage::Held => {
                let worn = world.worn_holsters_for(vessel);
                let chosen = (HOLSTER..).zip(worn).find(|&(id, _)| id == row);
                let (_, host) = chosen.context("no such holster")?;
                return self.dispose_holster(disposal, host);
            }
            CONSUME if asks_before_eating(world, vessel) => self.dispose_stage(Stage::Warning),
            CONSUME => return self.dispose_drink(Action::Consume(vessel)),
            YES => return self.dispose_drink(Action::ConsumeAnyway(vessel)),
            NO => self.dispose_stage(Stage::Drink),
            CONTAINER if world.pour_out_vessels().is_empty() => self.never_mind(),
            CONTAINER => self.dispose_stage(Stage::Containers),
            GROUND => self.dispose_stage(Stage::Squares(None)),
            SOME => self.ask_pour_amount(),
            _ if (SQUARE..KEG).contains(&row) => {
                let Stage::Squares(amount) = disposal.stage else {
                    bail!("no square to choose");
                };
                let key = row - SQUARE;
                let at = char::from_digit(key as u32, 10).and_then(|key| square(world, key));
                if !at.is_some_and(|at| world.can_drop_at(at)) {
                    self.observe_message(Message::new(
                        Tone::Warn,
                        "그곳에 쏟을 수 없습니다!",
                        "You can't pour there!",
                    ));
                    self.dispose_stage(Stage::Drink);
                    return Ok(());
                }
                let amount = amount.map_or_else(String::new, |n| format!(" {n}"));
                return self.dispose_pour(vessel, ONTO, format!("{key}{amount}"));
            }
            _ if (KEG..KEG + 10).contains(&row) => {
                if let Some(message) = self.keg_refusal(row - KEG) {
                    self.observe_message(message);
                    return Ok(());
                }
                return self.dispose_pour(vessel, CASK, (row - KEG).to_string());
            }
            _ if row >= VESSEL => {
                return self.dispose_pour(vessel, INTO, (row - VESSEL).to_string());
            }
            _ if row >= TANKS => {
                let Stage::Tanks(id) = disposal.stage else {
                    bail!("no tank to choose");
                };
                return self.dispose_pour(vessel, TANK, format!("{id} {}", row - TANKS));
            }
            _ if row >= VEHICLE => {
                let id = u32::try_from(row - VEHICLE)?;
                if tanks(world, id, vessel).len() > 1 {
                    self.dispose_stage(Stage::Tanks(id));
                    return Ok(());
                }
                return self.dispose_pour(vessel, TANK, id.to_string());
            }
            _ => bail!("no such choice"),
        }
        Ok(())
    }

    /// What BN `pour_into_keg` says when the keg takes nothing.
    fn keg_refusal(&self, key: u64) -> Option<Message> {
        let world = &self.mission.world;
        let at = square(world, char::from_digit(key as u32, 10)?)?;
        let (_, stack) = world.held_open_drink()?;
        if let Some((other, _)) = world.vessel_view(at)?.content {
            if other != stack.kind {
                let words = (
                    "%1$s에는 이미 %2$s(이)가 들어있어, 다른 액체를 넣을 수 없습니다.",
                    "The %1$s already contains some %2$s, you can't add a different liquid to it.",
                );
                let furniture = world.map().at(at)?.furniture?;
                return Some(menu_words(words, |lang| {
                    let keg = match lang.korean() {
                        true => Language::scenario_korean_tile_name(furniture).to_string(),
                        false => Language::En
                            .terrain_or_furniture_name(furniture)
                            .to_string(),
                    };
                    vec![keg, kind_name(lang, world, other).to_owned()]
                }));
            }
        }
        let full = world.clone().pour_out_into_keg(at).is_err();
        let words = ("%s(은)는 가득 찼다.", "The %s is full.");
        full.then(|| at_place(world, words, at, None))
    }

    fn ask_pour_amount(&mut self) {
        let world = &self.mission.world;
        let Some((_, stack)) = world.held_open_drink() else {
            return;
        };
        let label = [Language::Ko, Language::En].map(|lang| {
            let words = lang.text(
                "%1$s(을)를 얼마나 바닥에 붓습니까? 최대: %2$d 충전량. (0 입력 시 취소)",
                "Pour how many charges of %1$s onto the ground?  Max: %2$d charges.  (0 to cancel)",
            );
            let name = kind_name(lang, world, stack.kind);
            format_printf(words, &[name, &stack.charges.to_string()])
        });
        self.panel.edit = Some(Edit {
            field: AMOUNT.into(),
            label,
            text: stack.charges.to_string(),
            limit: 5,
        });
    }

    /// The answer to [`Self::ask_pour_amount`]. BN takes at most what there is.
    pub(in crate::controls) fn dispose_amount(&mut self, text: &str) -> Result<()> {
        let charges = self
            .mission
            .world
            .held_open_drink()
            .map_or(0, |h| h.1.charges);
        let text = text.trim();
        ensure!(text.bytes().all(|b| b.is_ascii_digit()), "give a number");
        let amount = text.parse::<u32>().unwrap_or(0);
        let amount = u16::try_from(amount).unwrap_or(u16::MAX).min(charges);
        if amount == 0 {
            self.never_mind();
            self.dispose_stage(Stage::Drink);
        } else {
            self.dispose_stage(Stage::Squares(Some(amount)));
        }
        Ok(())
    }

    fn dispose_pour(&mut self, vessel: u64, field: &str, text: String) -> Result<()> {
        let deed = Deed::Text {
            field: field.into(),
            text,
        };
        self.perform(&POUR_OUT, vessel, deed)?;
        self.dispose_rest()
    }

    /// One serving, by the same command as a drink from the bag.
    fn dispose_drink(&mut self, action: Action) -> Result<()> {
        let menu = self.panel.clone();
        self.cancel();
        self.mode = Mode::Carried;
        self.act(
            if matches!(action, Action::Consume(_)) {
                '!'
            } else {
                '.'
            },
            action,
        );
        if !self.settle()? && self.mode == Mode::Move && !self.mission.phase.finished() {
            self.mode = Mode::Panel;
            self.panel = menu;
        }
        self.dispose_rest()
    }

    /// Ask again, or go on once the vessel is empty.
    fn dispose_rest(&mut self) -> Result<()> {
        if self.mode != Mode::Panel || self.panel.dispose.is_none() {
            return Ok(());
        }
        if self.mission.phase.finished() || self.mission.world.hp() == 0 {
            self.cancel();
            return Ok(());
        }
        let world = &self.mission.world;
        if world.held_open_drink().is_some() {
            self.dispose_stage(Stage::Drink);
            return Ok(());
        }
        let disposal = self.panel.dispose.take().context("no vessel")?;
        let held = world.weapon_instance() == Some(disposal.vessel);
        self.cancel();
        if held {
            return self.after_disposal(disposal.next, disposal.vessel);
        }
        Ok(())
    }

    /// BN `Drop item`: the vessel goes down with its drink.
    fn dispose_drop(&mut self, disposal: Disposal) -> Result<()> {
        let Disposal { vessel, next, .. } = disposal;
        let position = self.mission.world.player();
        self.cancel();
        self.mode = Mode::Carried;
        self.menu.id = Some(vessel);
        let held = self.mission.world.instance(vessel);
        let count = held.context("nothing in the hands")?.count;
        let drop = Action::Drop {
            id: vessel,
            count,
            position,
        };
        self.request_item('.', drop)?;
        self.with_free_hands(next, vessel)
    }

    /// BN `Wear item`: the garment in the hands goes on.
    fn dispose_wear(&mut self, disposal: Disposal) -> Result<()> {
        let Disposal { vessel, next, .. } = disposal;
        self.cancel();
        self.mode = Mode::Carried;
        self.menu.id = Some(vessel);
        self.request_item('&', Action::Wear(vessel))?;
        self.with_free_hands(next, vessel)
    }

    /// BN `Store in %s`.
    fn dispose_holster(&mut self, disposal: Disposal, host: u64) -> Result<()> {
        let Disposal { vessel, next, .. } = disposal;
        let row = gear::Choice {
            verb: gear::Verb::Store,
            host,
            other: vessel,
            extra: 0,
        };
        let row = row.row().context("unaddressable holster")?;
        self.cancel();
        self.apply_once(row)?;
        self.with_free_hands(next, vessel)
    }

    /// Go on with what the player wanted, once the hands let go of `old`.
    fn with_free_hands(&mut self, next: Next, old: u64) -> Result<()> {
        let slept = self.settle()?;
        if slept || self.mode != Mode::Move || self.mission.phase.finished() {
            return Ok(());
        }
        let held = self.mission.world.weapon_instance() == Some(old);
        if held || matches!(next, Next::Gear(id) | Next::Hold(id) if id == old) {
            return Ok(());
        }
        self.after_disposal(next, old)
    }

    fn after_disposal(&mut self, next: Next, vessel: u64) -> Result<()> {
        match next {
            Next::Gear(id) => {
                let change = self.mission.world.gear_change(id);
                let gone = id == vessel && !matches!(change, Outcome::Stowed(_));
                if gone || change == Outcome::Blocked || takes(change) && self.ask_to_draw(id, next)
                {
                    return Ok(());
                }
                self.take_carried(Next::Gear(id))
            }
            Next::Hold(id) if self.mission.world.reach_square(id).is_some() => {
                self.wield_from_ground(id)
            }
            Next::Hold(id) => {
                if self.mission.world.wield_change(id) == Outcome::Blocked
                    || self.ask_to_draw(id, next)
                {
                    return Ok(());
                }
                self.take_carried(Next::Hold(id))
            }
            Next::Draw(panel, row) => self.begin(&panel, row, Deed::Act('.')),
            Next::Pickup(id) => self.hold_pickup(id, None, &[]),
            Next::PickupGroup(id, things) => self.hold_pickup(id, None, &things),
            Next::PickupPile(id, units) => self.hold_pickup(id, Some(units), &[]),
        }
    }
}
