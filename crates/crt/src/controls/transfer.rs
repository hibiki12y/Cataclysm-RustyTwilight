//! The transfer list: items of the bag, the squares and the cargo holds in
//! reach, moved to another of these places, and the switch for hauling. The
//! rules are `world::items::transfer` and `world::items::haul` of the core.
pub(crate) mod advanced;
pub(super) mod bags;
pub(crate) mod moves;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Point, TransferPlace as Place, TransferReport, TransferWhat as What, World};

use super::{
    panels::{Deed, PanelDef, Said, Step},
    Session,
};
use crate::{
    messages::Message,
    view::transfer::{
        cannot_put, hauled, list, moved, no_haul, no_hold, no_hold_there, no_other_hold,
        same_place, stayed,
    },
};

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "transfer",
    key: Some('('),
    label: ("옮기기", "Transfer"),
    available: |game| {
        let world = &game.mission.world;
        !game.mission.phase.finished()
            && world.survivor().is_some()
            && !world.transfer_places().is_empty()
            && !world.is_riding()
            && !world.mutation_powered("SHELL2")
            && world
                .vehicle_at(world.player())
                .map_or(true, |v| v.speed == 0)
    },
    open: |_| Step::Free,
    content: list,
    choose,
};

/// The field for a count and a place.
const MOVE: &str = "move";
pub(super) const MATERIAL_PICKUP: &str = "material_pickup";
pub(super) const MATERIAL_WIELD: &str = "material_wield";
pub(super) const EDGE_PICKUP: &str = "edge_pickup";
/// A part of a pickup list, which asks about interruptions itself.
pub(super) const LIST_PICKUP: &str = "list_pickup";

/// What a row stands for. Place rows are odd and item rows even, so that both
/// stay the same when other rows come or go.
pub(crate) enum Target {
    Place(Place),
    /// The lowest id of a group of items that look the same.
    Item(u64),
}

/// The offset of a square by its place in the rows: 1 is north-west.
pub(crate) fn square_code(world: &World, at: Point) -> u64 {
    let here = world.player();
    let dx = i64::from(at.x) - i64::from(here.x);
    let dy = i64::from(at.y) - i64::from(here.y);
    u64::try_from(3 * (dy + 1) + dx + 2).unwrap_or(0)
}

pub(crate) fn place_row(world: &World, place: Place) -> u64 {
    let code = match place {
        Place::Bag => 0,
        Place::Ground(at) => square_code(world, at),
        Place::Hold { vehicle, part } => 16 + ((u64::from(vehicle) << 16) | part as u64),
    };
    2 * code + 1
}

pub(crate) fn item_row(first: u64) -> Option<u64> {
    first.checked_mul(2)
}

/// The source of a row and, for an item row, its group of items. The list of a
/// pickup keeps the things of a bag apart from others.
fn source(world: &World, row: u64, picks: bool) -> Result<(Place, Option<Vec<u64>>)> {
    let places = world.transfer_places();
    let target = if row % 2 == 1 {
        let place = places.iter().find(|&&p| place_row(world, p) == row);
        Target::Place(*place.context("that place is gone")?)
    } else {
        Target::Item(row / 2)
    };
    match target {
        Target::Place(place) => Ok((place, None)),
        Target::Item(first) => places
            .into_iter()
            .find_map(|place| {
                let groups = match picks {
                    true => world.pickup_groups(place),
                    false => world.place_groups(place),
                };
                let group = groups.into_iter().find(|group| group[0] == first);
                group.map(|group| (place, Some(group)))
            })
            .context("those items are gone"),
    }
}

/// A refusal that the player reads.
fn said(message: Message) -> anyhow::Error {
    Said(message).into()
}

/// The square for a digit of the keypad, on which 7 8 9 lie to the north.
fn keypad(world: &World, digit: u32) -> Option<Point> {
    let here = world.player();
    let index = digit.checked_sub(1).filter(|&i| i < 9)? as i32;
    let x = i32::from(here.x) + index % 3 - 1;
    let y = i32::from(here.y) + 1 - index / 3;
    Some(Point {
        x: u16::try_from(x).ok()?,
        y: u16::try_from(y).ok()?,
    })
}

/// Cargo holds in reach, those with room first.
fn holds(world: &World) -> Vec<(Place, Point, bool)> {
    let mut holds: Vec<_> = world
        .transfer_places()
        .into_iter()
        .filter_map(|place| {
            let Place::Hold { vehicle, part } = place else {
                return None;
            };
            let at = world.transfer_hold_square(vehicle, part)?;
            let room = world
                .cargo_holds(vehicle)
                .iter()
                .any(|h| h.part == part && h.working && h.used_ml < h.capacity_ml);
            Some((place, at, room))
        })
        .collect();
    holds.sort_by_key(|&(_, _, room)| !room);
    holds
}

fn hold_at(world: &World, at: Point) -> Option<Place> {
    let found = holds(world).into_iter().find(|&(_, p, _)| p == at);
    found.map(|(place, _, _)| place)
}

/// BN's choice for a square with a cargo hold: the hold, unless it is empty
/// and something lies on the ground.
fn chosen_on(world: &World, at: Point) -> Result<Place> {
    let ground = Place::Ground(at);
    let places = world.transfer_places();
    if !places.contains(&ground) {
        return Err(said(cannot_put()));
    }
    // BN looks at the stacks themselves, with loose liquid and hidden items.
    let bare = !world.instances().any(|it| it.position == Some(at));
    let filled = |vehicle, part| {
        let holds = world.cargo_holds(vehicle);
        holds.iter().any(|h| h.part == part && !h.items.is_empty())
    };
    Ok(match hold_at(world, at) {
        Some(hold @ Place::Hold { vehicle, part }) if bare || filled(vehicle, part) => hold,
        _ => ground,
    })
}

/// A text such as `30 v6`, `4` or `2 b`.
fn parse(world: &World, text: &str) -> Result<(Option<u32>, Place)> {
    let words: Vec<_> = text.split_whitespace().collect();
    let (count, place) = match words[..] {
        [place] => (None, place),
        [count, place] => (Some(count.parse::<u32>().context("invalid count")?), place),
        _ => bail!("write a count and a place, or a place"),
    };
    let square = |digit: &str| {
        let digit = digit.parse::<u32>().ok();
        digit
            .and_then(|d| keypad(world, d))
            .context("no such square")
    };
    let place = if place == "b" {
        Place::Bag
    } else if let Some(digit) = place.strip_prefix('v') {
        hold_at(world, square(digit)?).ok_or_else(|| said(no_hold_there()))?
    } else {
        Place::Ground(square(place)?)
    };
    Ok((count, place))
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    if let Some(result) = advanced::perform(game, row, deed) {
        return result;
    }
    if let Some(result) = bags::perform(game, row, deed) {
        return result;
    }
    let asks = game.asks_about_transfers();
    let world = &mut game.mission.world;
    if *deed == Deed::Act('h') {
        if !world.hauling() {
            world.haul_check().map_err(|block| said(no_haul(block)))?;
        }
        let on = world.toggle_haul()?;
        let message = hauled(world, on);
        game.tell(message);
        return Ok(Step::Changed);
    }
    if let Deed::Text { field, text } = deed {
        if field == EDGE_PICKUP {
            ensure!(
                game.mission.scenario_world() && row % 2 == 0,
                "invalid pickup"
            );
            let (key, count) = text.split_once(' ').context("invalid pickup")?;
            let dir = super::direction_for_key(key.parse()?).context("invalid pickup direction")?;
            let world = &mut game.mission.world;
            let mut report = world.pickup_from_neighbor(dir, row / 2, count.parse()?)?;
            if report.moved == 0 {
                return Err(said(stayed(report)));
            }
            return Ok(tell_piece(game, &mut report));
        }
    }
    let picks = matches!(deed, Deed::Text { field, .. }
        if [MATERIAL_WIELD, MATERIAL_PICKUP, LIST_PICKUP].contains(&field.as_str()));
    let (from, group) = source(world, row, picks)?;
    let (count, to) = match deed {
        Deed::Text { field, text } if field == MATERIAL_WIELD => {
            ensure!(
                group.is_some() && matches!(from, Place::Ground(_)),
                "missing material stack"
            );
            let (amount, key) = text.split_once(' ').context("invalid material choice")?;
            let gear = match key {
                "w" => crt_core::PickupGear::Wield,
                "1" => crt_core::PickupGear::StowAndWield,
                "2" => crt_core::PickupGear::DropAndWield,
                // The other answers have their key of the pickup list.
                _ => key
                    .parse()
                    .ok()
                    .and_then(|key| super::items::pickup::recorded_gear(world, key))
                    .context("invalid material swap")?,
            };
            let before = world.elapsed_moves();
            let outcome = world.wield_materials(row / 2, amount.parse()?, gear)?;
            let spent = world.elapsed_moves() - before;
            game.mission.clear_work_reports();
            game.mission.last = Some((outcome, spent));
            game.mission.update_valley();
            return Ok(Step::Changed);
        }
        Deed::Text { field, text } if field == MATERIAL_PICKUP => {
            let count = text.parse::<usize>()?;
            let ids = group
                .as_deref()
                .and_then(|g| g.get(..count))
                .context("invalid material count")?;
            let before = world.elapsed_moves();
            let taken = world.pickup_materials(ids)?;
            let kind = world.last_pickup().context("missing pickup")?;
            let spent = world.elapsed_moves() - before;
            game.mission.clear_work_reports();
            game.mission.last = Some((crt_core::Outcome::PickedUp(kind), spent));
            game.mission.update_valley();
            return Ok(if taken == count {
                Step::Changed
            } else {
                Step::Then(super::panels::After::Map)
            });
        }
        Deed::Text { field, text } if field == LIST_PICKUP => {
            let ids = group.as_deref().context("missing stack")?;
            let what = What::Items {
                ids,
                amount: Some(text.parse()?),
            };
            let mut report = world.transfer_nearby(from.into(), what, Place::Bag.into())?;
            if report.moved == 0 {
                return Err(said(stayed(report)));
            }
            return Ok(tell_piece(game, &mut report));
        }
        Deed::Act('.') if from == Place::Bag => (None, Place::Ground(world.player())),
        Deed::Act('.' | 'b') => (None, Place::Bag),
        Deed::Act('f') => (None, Place::Ground(world.player())),
        Deed::Act('v') => {
            let here = world.player();
            let mut found = holds(world);
            found.retain(|&(place, _, _)| place != from);
            let ids = group.clone().unwrap_or_else(|| world.place_items(from));
            // One that takes something first, then the one underfoot.
            found.sort_by_key(|&(place, at, _)| (!world.transfer_fits(&ids, place), at != here));
            let none = || match from {
                Place::Hold { .. } => no_other_hold(),
                _ => no_hold(),
            };
            let first = found.first().ok_or_else(|| said(none()))?;
            (None, first.0)
        }
        Deed::Act('x') => {
            return Ok(Step::Square {
                from: world.player(),
            })
        }
        Deed::Act('c') => {
            return Ok(Step::Text {
                field: MOVE,
                label: (
                    "개수와 곳: b 가방, 1-9 바닥, v1-v9 화물칸",
                    "Count and place: b bag, 1-9 ground, v1-v9 hold",
                ),
                text: String::new(),
                limit: 16,
            })
        }
        Deed::Square(at) => (None, chosen_on(world, *at)?),
        Deed::Text { field, text } if field == MOVE => parse(world, text)?,
        _ => bail!("no such action"),
    };
    let what = match &group {
        Some(ids) => What::Items { ids, amount: count },
        None => {
            ensure!(count.is_none(), "a whole place takes no count");
            What::Everything
        }
    };
    if from == to {
        return Err(said(same_place()));
    }
    if world.check_transfer(from, to).is_err() {
        return Err(said(cannot_put()));
    }
    if asks {
        let ids = group.unwrap_or_else(|| world.loose_items(from));
        let source = moves::Source::new(world, from.into(), ids, count)?;
        let moves = moves::Moves::new(to.into(), [source]);
        return moves::go_on(game, moves, Default::default());
    }
    let report: TransferReport = world.transfer(from, what, to)?;
    if report.moved == 0 {
        return Err(said(stayed(report)));
    }
    let message = moved(world, to, report);
    game.tell(message);
    Ok(Step::Changed)
}

/// Report a part of a pickup list. The list itself counts what an interruption
/// left, if it can ask about it.
fn tell_piece(game: &mut Session, report: &mut TransferReport) -> Step {
    let cut = report.reason == Some(crt_core::TransferStays::Interrupted);
    let whole = report.left == 0 && !cut;
    if cut && game.asks_about_transfers() {
        report.left = 0;
    }
    game.tell(moved(&game.mission.world, Place::Bag, *report));
    if whole {
        Step::Changed
    } else {
        Step::Then(super::panels::After::Map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        checkpoint,
        client::{
            tests::{assert_same, checkout, encode, Table},
            Command, Refused,
        },
        mission::{CampaignRules, Start},
        view::{Language, View},
    };
    use crt_core::{Survivor, Wave};
    use serde_json::json;
    use unicode_width::UnicodeWidthStr;

    /// A new campaign with these items in the bag.
    fn game(rules: CampaignRules, items: &[&str]) -> (Session<'static>, Vec<u64>) {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        let ids = items
            .iter()
            .map(|id| {
                let world = &mut game.mission.world;
                let kind = world.map().catalog().item_kind(id).unwrap();
                world.give_starting_item(kind).unwrap()
            })
            .collect();
        (game, ids)
    }

    /// Commands arrive as JSON, as from a client in another process.
    fn send(table: &mut Table, command: serde_json::Value, game: &mut Session<'static>) {
        let command: Command = serde_json::from_value(command).unwrap();
        table.done(command, game);
    }

    fn choose(row: u64, action: char) -> serde_json::Value {
        json!({"cmd": "choose", "panel": "transfer", "row": row, "action": action.to_string()})
    }

    fn reload(game: &Session) -> Session<'static> {
        let (data, maps) = checkout();
        checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
    }

    /// The row of the group that starts with this item.
    fn row(item: u64) -> u64 {
        item_row(item).unwrap()
    }

    /// Frames of both languages at both sizes stay inside the screen and show
    /// every one of the texts.
    fn check_frames(game: &Session, shown: impl Fn(Language) -> Vec<&'static str>) {
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(game, cols, rows);
                assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                for line in frame.lines() {
                    assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
                }
                let packed = |text: &str| text.split_whitespace().collect::<String>();
                for text in shown(language) {
                    assert!(packed(&frame).contains(&packed(text)), "{text}\n{frame}");
                }
            }
        }
    }

    /// Move an item to the floor and the whole floor back by JSON commands
    /// alone. A save in between and a replay of the history give the same game.
    #[test]
    fn a_transfer_is_shown_done_saved_and_replayed() {
        let start = || game(CampaignRules::default(), &["rock", "rag"]);
        let (mut game, ids) = start();
        let mut table = Table::new(&game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": "transfer"}),
            &mut game,
        );
        check_frames(&game, |language| {
            vec![
                language.text("옮기기", "Transfer"),
                language.text("가방", "Bag"),
                "rock",
            ]
        });
        send(&mut table, choose(row(ids[0]), '.'), &mut game);
        let world = &game.mission.world;
        assert_eq!(
            world.instance(ids[0]).unwrap().position,
            Some(world.player())
        );
        assert!(game.panel().is_some());
        check_frames(&game, |language| {
            vec![language.text("발밑: 1개를 옮겼습니다.", "Moved 1 to Floor.")]
        });
        let mut game = {
            let copy = reload(&game);
            assert_same(&game, &copy, "saved in the middle");
            copy
        };
        let floor = place_row(
            &game.mission.world,
            Place::Ground(game.mission.world.player()),
        );
        send(&mut table, choose(floor, '.'), &mut game);
        assert!(game
            .mission
            .world
            .instance(ids[0])
            .unwrap()
            .position
            .is_none());
        assert_eq!(
            game.commands(),
            format!("{{transfer:{}:.}}{{transfer:{floor}:.}}", row(ids[0]))
        );
        let (mut copy, _) = start();
        copy.replay(game.commands()).unwrap();
        send(&mut table, json!({"cmd": "back"}), &mut game);
        assert_same(&game, &copy, "replayed");
    }

    /// The count and place field: what names no place, or asks too much, is
    /// refused and leaves no trace.
    #[test]
    fn a_wrong_count_or_place_changes_nothing() {
        let (mut game, ids) = game(CampaignRules::default(), &["rock"]);
        game.open_panel(PANEL.id).unwrap();
        let before = encode(&game);
        let typed = |text: &str| Deed::Text {
            field: MOVE.into(),
            text: text.into(),
        };
        for text in ["0 b", "abc", "10", "v0", "2 4", "b", "v5"] {
            assert!(
                game.choose(PANEL.id, row(ids[0]), typed(text)).is_err(),
                "{text}"
            );
        }
        let bag = place_row(&game.mission.world, Place::Bag);
        assert!(game.choose(PANEL.id, bag, typed("1 5")).is_err());
        assert!(encode(&game) == before);
        game.choose(PANEL.id, row(ids[0]), typed("1 5")).unwrap();
        assert!(encode(&game) != before);
    }

    /// Hauling is switched on in the list, the next step brings the item, and
    /// the save and the replay of switch and step are equal.
    #[test]
    fn a_haul_is_switched_saved_and_replayed() {
        let start = || game(CampaignRules::default(), &["rock"]);
        let (mut game, ids) = start();
        let mut table = Table::new(&game);
        game.open_panel(PANEL.id).unwrap();
        send(&mut table, choose(row(ids[0]), '.'), &mut game);
        let bag = place_row(&game.mission.world, Place::Bag);
        send(&mut table, choose(bag, 'h'), &mut game);
        assert!(game.mission.world.hauling());
        check_frames(
            &game,
            |language| vec![language.text("끌기 켜짐", "hauling")],
        );
        send(&mut table, json!({"cmd": "back"}), &mut game);
        let world = &game.mission.world;
        let (key, to) = [
            ("right", crt_core::Direction::East),
            ("left", crt_core::Direction::West),
            ("up", crt_core::Direction::North),
            ("down", crt_core::Direction::South),
        ]
        .into_iter()
        .filter_map(|(key, way)| Some((key, world.player().neighbor(way)?)))
        .find(|&(_, p)| world.map().standing_cost(p).is_some() && world.can_drop_at(p))
        .unwrap();
        send(&mut table, json!({"cmd": "press", "key": key}), &mut game);
        assert_eq!(game.mission.world.player(), to);
        assert_eq!(
            game.mission.world.instance(ids[0]).unwrap().position,
            Some(to)
        );
        let copy = reload(&game);
        assert_same(&game, &copy, "hauling");
        let (mut copy, _) = start();
        copy.replay(game.commands()).unwrap();
        assert_same(&game, &copy, "replayed");
    }

    /// A campaign of 0.208.0 has no transfer list, not even for a replay.
    #[test]
    fn an_earlier_campaign_has_no_transfer_list() {
        let older = CampaignRules::Wave(Wave::of_release("0.208.0").unwrap());
        let (mut game, _) = game(older, &["rock"]);
        assert!(game.lists().all(|def| def.id != PANEL.id));
        assert!(game.open_panel(PANEL.id).is_err());
        let mut table = Table::new(&game);
        table.refused(
            Command::Panel {
                id: "transfer".into(),
            },
            &mut game,
            Refused::Gone,
        );
        assert!(game.replay("{transfer:1:h}").is_err());
    }

    /// A new campaign with these items in the bag and an empty cart beside
    /// the survivor. Returns the square of the cart.
    fn with_cart(items: &[&str]) -> (Session<'static>, Vec<u64>, Point) {
        let (mut game, ids) = game(CampaignRules::default(), items);
        let world = &mut game.mission.world;
        let at = [7, 9, 3, 1, 4, 6, 8, 2]
            .into_iter()
            .filter_map(|digit| keypad(world, digit))
            .collect::<Vec<_>>()
            .into_iter()
            .find(|&at| {
                world
                    .spawn_vehicle("shopping_cart", at, crt_core::Direction::East, 0)
                    .is_ok()
            })
            .expect("room for a cart");
        (game, ids, at)
    }

    /// The action for a hold moves the chosen item into the cart beside the
    /// survivor, the message names it, and a save keeps it there.
    #[test]
    fn an_item_is_moved_into_a_hold() {
        let (mut game, ids, _) = with_cart(&["rock"]);
        let mut table = Table::new(&game);
        game.open_panel(PANEL.id).unwrap();
        send(&mut table, choose(row(ids[0]), 'v'), &mut game);
        assert!(game.mission.world.cargo_item(ids[0]).is_some());
        check_frames(&game, |language| {
            vec![language.text("1개를 옮겼습니다.", "Moved 1 to Hold")]
        });
        assert_same(&game, &reload(&game), "in the hold");
    }

    /// What stays behind is counted in the message.
    #[test]
    fn a_left_item_is_counted_in_the_message() {
        let (mut game, _) = game(CampaignRules::default(), &[]);
        let world = &mut game.mission.world;
        let (_, at) = (1..=9)
            .filter_map(|digit| Some((digit, keypad(world, digit)?)))
            .collect::<Vec<_>>()
            .into_iter()
            .find(|&(digit, at)| digit != 5 && world.place_item_by_id(at, "rock", 1).is_ok())
            .unwrap();
        world.place_item_by_id(at, "bio_laser_gun", 1).unwrap();
        let row = place_row(world, Place::Ground(at));
        game.open_panel(PANEL.id).unwrap();
        let mut table = Table::new(&game);
        send(&mut table, choose(row, 'b'), &mut game);
        check_frames(&game, |language| {
            vec![language.text("1개를 남겼습니다.", "You pick up: 1 rock. Left 1.")]
        });
    }

    /// What: a part of a stack that goes into the bag is told as a pickup, with
    /// its name and count. Why: BN says "You pick up: 2 nails", and the line
    /// was "Moved 2 to Bag." How: take two of the nails beside the survivor, then
    /// a pile of two types, which keeps the short line with the number of all.
    #[test]
    fn a_part_of_a_stack_is_told_as_a_pickup() {
        let (mut game, _) = game(CampaignRules::default(), &[]);
        let world = &mut game.mission.world;
        let (at, nails) = (1..=9)
            .filter(|&digit| digit != 5)
            .filter_map(|digit| keypad(world, digit))
            .collect::<Vec<_>>()
            .into_iter()
            .find_map(|at| Some((at, world.place_single_by_id(at, "nail").ok()?)))
            .unwrap();
        assert!(world.item_units(nails) > 2);
        let part = |text: &str| Deed::Text {
            field: MOVE.into(),
            text: text.into(),
        };
        let told = |game: &Session| {
            let (_, last) = game.visible_messages().next().expect("a message");
            [Language::En, Language::Ko].map(|lang| last.message.text(lang).to_owned())
        };
        game.perform(&PANEL, row(nails), part("2 b")).unwrap();
        assert_eq!(told(&game), ["You pick up: 2 nails", "획득: 2개 못"]);

        let world = &mut game.mission.world;
        let left = world.item_units(nails);
        world.place_single_by_id(at, "rock").unwrap();
        let pile = place_row(world, Place::Ground(at));
        game.perform(&PANEL, pile, Deed::Act('b')).unwrap();
        assert_eq!(told(&game)[0], format!("Moved {} to Bag.", left + 1));
    }

    /// The notice row of both languages at both sizes has the answer and no
    /// longer the news of the move before.
    fn check_answer(game: &Session, ko: &str, en: &str) {
        for (language, text, old) in [
            (Language::Ko, ko, "1개를 남겼습니다."),
            (Language::En, en, "Left 1."),
        ] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(game, cols, rows);
                let notice = frame.lines().nth(2).unwrap();
                assert!(notice.contains(text), "{text}\n{frame}");
                assert!(!notice.contains(old), "{frame}");
            }
        }
    }

    /// What: a choice that can move or haul nothing says why. Why: the news of
    /// an earlier move stayed and looked like its answer. How: move a rock and
    /// a built-in gun into the bag, so that the gun stays, then try choices
    /// that change nothing, by key, by command and by typed text.
    #[test]
    fn a_choice_that_does_nothing_says_why() {
        let (mut game, _) = game(CampaignRules::default(), &[]);
        let world = &mut game.mission.world;
        let (digit, at) = (1..=9)
            .filter_map(|digit| Some((digit, keypad(world, digit)?)))
            .collect::<Vec<_>>()
            .into_iter()
            .find(|&(digit, at)| digit != 5 && world.place_item_by_id(at, "rock", 1).is_ok())
            .unwrap();
        world.place_item_by_id(at, "bio_laser_gun", 1).unwrap();
        let pile = place_row(world, Place::Ground(at));
        game.open_panel(PANEL.id).unwrap();
        let mut table = Table::new(&game);
        send(&mut table, choose(pile, 'b'), &mut game);
        let gun = game.mission.world.place_items(Place::Ground(at));
        let gun = row(gun[0]);

        let before = encode(&game);
        let mut refused = |command: serde_json::Value, game: &mut Session<'static>| {
            let command: Command = serde_json::from_value(command).unwrap();
            table.refused(command, game, Refused::NotNow);
        };
        refused(choose(gun, 'b'), &mut game);
        check_answer(
            &game,
            "1개를 옮기지 못했습니다. 옮길 수 없는 물품입니다.",
            "Nothing moved, left 1. Cannot be moved.",
        );
        let bag = place_row(&game.mission.world, Place::Bag);
        refused(choose(bag, 'b'), &mut game);
        check_answer(
            &game,
            "가져올 곳과 넣을 곳이 같습니다.",
            "Source and destination are the same.",
        );
        refused(choose(gun, 'v'), &mut game);
        check_answer(
            &game,
            "손이 닿는 화물칸이 없습니다.",
            "No cargo hold in reach.",
        );
        refused(choose(bag, 'h'), &mut game);
        check_answer(
            &game,
            "여기에 끌고 갈 아이템이 없습니다.",
            "There are no items to haul here.",
        );
        assert!(encode(&game) == before);

        // The typed field stays open and keeps the reason.
        game.pick(PANEL.id, gun, 'c').unwrap();
        game.key('b').unwrap();
        assert!(game.key('\n').is_err());
        assert!(game.text_field().is_some());
        check_answer(
            &game,
            "1개를 옮기지 못했습니다. 옮길 수 없는 물품입니다.",
            "Nothing moved, left 1. Cannot be moved.",
        );
        game.key('\u{8}').unwrap();
        for key in format!("v{digit}").chars() {
            game.key(key).unwrap();
        }
        assert!(game.key('\n').is_err());
        check_answer(
            &game,
            "그 칸에는 손이 닿는 화물칸이 없습니다.",
            "No cargo hold in reach on that square.",
        );
    }

    /// What: the hold action on a row of the only hold says that there is no
    /// other one. Why: it said that none was in reach beside a listed hold.
    /// How: move a rock into the cart, then choose its row for a hold again.
    #[test]
    fn the_only_hold_is_not_called_out_of_reach() {
        let (mut game, ids, _) = with_cart(&["rock"]);
        let mut table = Table::new(&game);
        game.open_panel(PANEL.id).unwrap();
        send(&mut table, choose(row(ids[0]), 'v'), &mut game);
        let before = encode(&game);
        let command: Command = serde_json::from_value(choose(row(ids[0]), 'v')).unwrap();
        table.refused(command, &mut game, Refused::NotNow);
        for language in [Language::Ko, Language::En] {
            let view = View {
                language,
                color: false,
            };
            let text = language.text(
                "손이 닿는 다른 화물칸이 없습니다.",
                "No other cargo hold in reach.",
            );
            let frame = view.frame(&game, 80, 24);
            assert!(frame.lines().nth(2).unwrap().contains(text), "{frame}");
        }
        assert!(encode(&game) == before);
    }

    /// BN looks at all that lies on a square with a cart: loose liquid keeps
    /// the ground chosen although the list cannot move it.
    #[test]
    fn a_puddle_beside_an_empty_hold_chooses_the_ground() {
        let (mut game, ids, at) = with_cart(&["rock"]);
        let world = &mut game.mission.world;
        assert!(matches!(chosen_on(world, at).unwrap(), Place::Hold { .. }));
        world.place_item_by_id(at, "water", 1).unwrap();
        assert_eq!(chosen_on(world, at).unwrap(), Place::Ground(at));
        game.open_panel(PANEL.id).unwrap();
        game.choose(PANEL.id, row(ids[0]), Deed::Square(at))
            .unwrap();
        let world = &game.mission.world;
        assert_eq!(world.instance(ids[0]).unwrap().position, Some(at));
    }

    /// Magazines of one type differ by their rounds, which the row shows.
    #[test]
    fn a_magazine_row_shows_its_rounds() {
        let (mut game, _) = game(CampaignRules::default(), &["glockmag"]);
        game.open_panel(PANEL.id).unwrap();
        check_frames(&game, |_| vec!["(0)"]);
    }

    /// A loaded magazine shows its rounds in the bag and in a hold, so that it
    /// stays apart from an empty one of the same type. Check: load one by way
    /// of a pistol, then read the list before and after both go into a cart.
    #[test]
    fn loaded_and_empty_magazines_stay_apart_in_a_hold() {
        let (mut game, ids, _) = with_cart(&["glock_19", "glockmag", "9mm", "glockmag"]);
        let world = &mut game.mission.world;
        world.wield_starting_item(ids[0]).unwrap();
        world.apply(crt_core::Action::Reload);
        world.apply(crt_core::Action::Unload);
        let mags = [ids[1], ids[3]];
        let rounds = |world: &World| {
            let mut rounds = mags.map(|id| world.magazine_load(id).map_or(0, |m| m.1));
            rounds.sort_unstable();
            rounds
        };
        assert_eq!(rounds(world), [0, 15]);
        game.open_panel(PANEL.id).unwrap();
        check_frames(&game, |_| vec!["(0)", "(15)"]);
        let mut table = Table::new(&game);
        for id in mags {
            send(&mut table, choose(row(id), 'v'), &mut game);
            assert!(game.mission.world.cargo_item(id).is_some());
        }
        assert_eq!(rounds(&game.mission.world), [0, 15]);
        check_frames(&game, |_| vec!["(0)", "(15)"]);
    }

    /// A haul that running ended, then a save and a load: the next pace change
    /// keeps the one that ended the haul in the history. A restart forgets the
    /// mark, so three changes shorten to one again.
    #[test]
    fn a_loaded_game_keeps_the_end_of_a_haul_in_its_history() {
        let start = || game(CampaignRules::default(), &["rock"]);
        let (mut game, ids) = start();
        let mut table = Table::new(&game);
        game.open_panel(PANEL.id).unwrap();
        send(&mut table, choose(row(ids[0]), '.'), &mut game);
        send(&mut table, json!({"cmd": "back"}), &mut game);
        let pace = || json!({"cmd": "press", "key": {"char": "!"}});
        send(&mut table, pace(), &mut game);
        game.open_panel(PANEL.id).unwrap();
        let bag = place_row(&game.mission.world, Place::Bag);
        send(&mut table, choose(bag, 'h'), &mut game);
        send(&mut table, json!({"cmd": "back"}), &mut game);
        for _ in 0..2 {
            send(&mut table, pace(), &mut game);
        }
        assert!(!game.mission.world.hauling());
        let mut loaded = reload(&game);
        let mut loaded_table = Table::new(&loaded);
        send(&mut loaded_table, pace(), &mut loaded);
        send(&mut table, pace(), &mut game);
        assert_eq!(loaded.commands(), game.commands());
        let (mut copy, _) = start();
        copy.replay(loaded.commands()).unwrap();
        assert!(!copy.mission.world.hauling(), "{}", loaded.commands());

        // Behind the history that the haul left, the mark would still lie.
        game.key('r').unwrap();
        for _ in 0..3 {
            send(&mut table, pace(), &mut game);
        }
        assert_eq!(game.commands(), "!");
    }

    /// Walk, run and walk again while hauling: running ended the haul, so the
    /// history keeps all three and a replay ends in the same game.
    #[test]
    fn a_haul_that_running_ended_is_replayed() {
        let start = || game(CampaignRules::default(), &["rock"]);
        let (mut game, ids) = start();
        let mut table = Table::new(&game);
        game.open_panel(PANEL.id).unwrap();
        send(&mut table, choose(row(ids[0]), '.'), &mut game);
        send(&mut table, json!({"cmd": "back"}), &mut game);
        let pace = || json!({"cmd": "press", "key": {"char": "!"}});
        send(&mut table, pace(), &mut game);
        game.open_panel(PANEL.id).unwrap();
        let bag = place_row(&game.mission.world, Place::Bag);
        send(&mut table, choose(bag, 'h'), &mut game);
        send(&mut table, json!({"cmd": "back"}), &mut game);
        for _ in 0..3 {
            send(&mut table, pace(), &mut game);
        }
        assert!(!game.mission.world.hauling());
        assert!(game.commands().ends_with("!!!"), "{}", game.commands());
        let (mut copy, _) = start();
        copy.replay(game.commands()).unwrap();
        assert_same(&game, &copy, "replayed");
        assert!(!copy.mission.world.hauling());
    }
}
