//! The transfer list: items of the bag, the squares and the cargo holds in
//! reach, moved to another of these places, and the switch for hauling. The
//! rules are `world::items::transfer` and `world::items::haul` of the core.
use anyhow::{bail, ensure, Context, Result};
use crt_core::{Point, TransferPlace as Place, TransferReport, TransferWhat as What, World};

use super::{
    panels::{Deed, PanelDef, Step},
    Session,
};
use crate::view::transfer::{hauled, list, moved, refusal};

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

/// The source of a row and, for an item row, its group of items.
fn source(world: &World, row: u64) -> Result<(Place, Option<Vec<u64>>)> {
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
                let mut groups = world.place_groups(place).into_iter();
                let group = groups.find(|group| group[0] == first);
                group.map(|group| (place, Some(group)))
            })
            .context("those items are gone"),
    }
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
    ensure!(places.contains(&ground), "that square is out of reach");
    Ok(match hold_at(world, at) {
        Some(hold)
            if !world.place_items(hold).is_empty() || world.place_items(ground).is_empty() =>
        {
            hold
        }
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
        hold_at(world, square(digit)?).context("no cargo hold there")?
    } else {
        Place::Ground(square(place)?)
    };
    Ok((count, place))
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    if *deed == Deed::Act('h') {
        let on = world.toggle_haul()?;
        let message = hauled(world, on);
        game.tell(message);
        return Ok(Step::Changed);
    }
    let (from, group) = source(world, row)?;
    let (count, to) = match deed {
        Deed::Act('.') if from == Place::Bag => (None, Place::Ground(world.player())),
        Deed::Act('.' | 'b') => (None, Place::Bag),
        Deed::Act('f') => (None, Place::Ground(world.player())),
        Deed::Act('v') => {
            let here = world.player();
            let mut found = holds(world);
            found.retain(|&(place, _, room)| room && place != from);
            found.sort_by_key(|&(_, at, _)| at != here);
            let first = found.first().context("no cargo hold with room")?;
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
    let report: TransferReport = world.transfer(from, what, to)?;
    if report.moved == 0 {
        bail!("{}", refusal(report.reason));
    }
    let message = moved(world, to, report);
    game.tell(message);
    Ok(Step::Changed)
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
}
