//! Setting a carried trap from the use menu, as in `place_trap_actor::use`:
//! first the square, then whether to bury it.
use super::super::{
    gadget_uses,
    panels::{After, Deed, Said, Step},
    Session,
};
use crate::{
    messages::Message,
    view::{
        marks::Tone,
        names::{bn_message, said_name},
        Language,
    },
};
use anyhow::{bail, ensure, Context, Result};
use crt_core::{Point, TrapBlock, TrapChoice, TrapTool, World};

pub(crate) const ACTION: &str = "place_trap";

fn tool<'a>(world: &World<'a>, item: u64) -> Option<&'a TrapTool> {
    let kind = world.instance(item)?.kind;
    let def = world.map().catalog().definition_for_item(kind)?;
    def.trap_tool.as_ref()
}

fn named(world: &World, item: u64, language: Language) -> String {
    world.instance(item).map_or_else(String::new, |it| {
        said_name(language, world, it.kind).to_owned()
    })
}

/// The question over the map while the player chooses a square.
pub(crate) fn where_to(world: &World, row: u64, language: Language) -> Option<String> {
    let (item, _) = super::unpacked(row).ok()?;
    let name = named(world, item, language);
    let (ko, en) = (
        format!("{name}(을)를 어디에 놓습니까?"),
        format!("Place {name} where?"),
    );
    Some(language.text(&ko, &en).to_owned())
}

/// BN's `bury_question`.
pub(crate) fn question<'a>(world: &World<'a>, item: u64, language: Language) -> &'a str {
    let text = tool(world, item).map_or("", |tool| tool.bury_question.as_str());
    language.text(bn_message(text).unwrap_or(text), text)
}

pub(super) fn choose(game: &mut Session, item: u64, deed: &Deed) -> Result<Step> {
    let world = &game.mission.world;
    let at = match *deed {
        Deed::Square(at) => at,
        Deed::Act('.') => {
            return Ok(Step::Square {
                from: world.player(),
            })
        }
        _ => bail!("no such action"),
    };
    let rows: Vec<_> = world.trap_choices(at).into_iter().collect();
    let mut rows = rows.into_iter().filter(|row| row.instance == item);
    let Some(surface) = rows.next() else {
        let far = Message::new(
            Tone::Plain,
            "바로 옆 칸만 고를 수 있습니다.",
            "Choose a square next to you.",
        );
        return Err(Said(far).into());
    };
    if let Some(block) = surface.blocked {
        return Err(Said(refusal(world, at, &surface, block)).into());
    }
    let buried = rows.next().is_some_and(|row| row.blocked.is_none());
    // A trap that is still unseen goes off before BN asks to bury this one.
    if buried && world.clone().deploy_trap(at, item, false)?.is_some() {
        return gadget_uses::bury_page(item, at).context("too many items");
    }
    set(game, item, at, false)
}

/// Set the trap, or run into one that nobody saw.
pub(crate) fn set(game: &mut Session, item: u64, at: Point, bury: bool) -> Result<Step> {
    let world = &mut game.mission.world;
    let tool = tool(world, item).context("no such trap")?;
    let setup = tool.bury.as_ref().filter(|_| bury).unwrap_or(&tool.surface);
    let from = world.player();
    let message = if let Some(center) = world.deploy_trap(at, item, bury)? {
        let away = from.x.abs_diff(center.x).max(from.y.abs_diff(center.y));
        let ground = world.map().at(at).context("no such square")?.terrain;
        let said = |text: &str, ground: &str| {
            text.replace("%d", &away.to_string())
                .replace("%s", &ground.to_lowercase())
        };
        let text = setup.done_message.as_str();
        let korean = bn_message(text).unwrap_or(text);
        Message::new(
            Tone::Plain,
            &said(korean, Language::scenario_korean_tile_name(ground)),
            &said(text, &ground.name),
        )
    } else {
        let event = world.trap_event().context("missing trap contact")?;
        let trap = world.map().catalog().trap(&event.id);
        let name = |language: Language| trap.map_or("", |trap| language.trap_name(trap));
        Message::new(
            Tone::Danger,
            &format!("{}(을)를 작동시킵니다!", name(Language::Ko)),
            &format!("You trigger a {}!", name(Language::En)),
        )
    };
    ensure!(message.valid(), "the trap has no words");
    game.tell(message);
    Ok(Step::Then(After::Map))
}

/// `place_trap_actor::is_allowed`.
fn refusal(world: &World, at: Point, row: &TrapChoice, why: TrapBlock) -> Message {
    let ko = named(world, row.instance, Language::Ko);
    let en = named(world, row.instance, Language::En);
    let (mut korean, mut english) = match why {
        TrapBlock::Underfoot => (
            format!("네, 그대로 {ko}(을)를 발등에 던지세요. 진짜 빌어먹게 똑똑하시네요."),
            format!("Yeah.  Place the {en} at your feet.  Real damn smart move."),
        ),
        TrapBlock::Supports => (
            format!("{ko}(은)는 단단한 타일 둘 사이에 위치해야 합니다."),
            format!("You must place the {en} between two solid tiles."),
        ),
        TrapBlock::Terrain => {
            let near = tool(world, row.instance)
                .and_then(|tool| tool.needs_neighbor_terrain.as_deref())
                .and_then(|id| world.map().catalog().terrain(id));
            let near_ko = near.map_or("", Language::scenario_korean_tile_name);
            let near_en = near.map_or("", |tile| tile.name.as_str());
            (
                format!("{ko}(은)는 {near_ko}(와)과 인접한 위치에 있어야 합니다."),
                format!("The {en} needs a {near_en} adjacent to it."),
            )
        }
        TrapBlock::Occupied => (
            format!("{ko}(을)를 그곳에 놓을 수 없습니다. 이미 함정이 설치되어 있습니다."),
            format!("You can't place a {en} there.  It contains a trap already."),
        ),
        TrapBlock::Underwater => (
            "수중에서는 할 수 없습니다.".to_owned(),
            "You can't do that while underwater.".to_owned(),
        ),
        // Nothing of BN: the trap needs a part of the game that is not here.
        TrapBlock::LuaRequired | TrapBlock::Unsupported => (
            "아직 작동을 지원하지 않는 장치입니다.".to_owned(),
            "This device's trigger is not supported yet.".to_owned(),
        ),
        TrapBlock::Surface | TrapBlock::NoRoom => (
            format!("{ko}(을)를 그곳에 설치할 수 없습니다."),
            format!("You can't place a {en} there."),
        ),
    };
    let data = world.map().catalog();
    let wide = tool(world, row.instance)
        .filter(|_| row.center != Some(at) && why != TrapBlock::Underfoot)
        .and_then(|tool| {
            let inner = data.trap(&tool.surface.trap)?;
            let outer = data.trap(tool.outer_layer_trap.as_deref()?)?;
            Some((
                outer.trap_radius,
                u16::from(inner.trap_radius) + u16::from(outer.trap_radius) + 1,
            ))
        });
    if let Some((radius, away)) = wide {
        korean += &format!(
            " 그 함정은 최소한 {radius}타일 반경이 깨끗해야 합니다. 당신을 중심으로 {away}타일만큼요."
        );
        english += &format!(
            "  That trap needs a space in {radius} tiles radius to be clear, centered {away} tiles from you."
        );
    }
    Message::new(Tone::Plain, &korean, &english)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{
            tests::{assert_same, checkout, shelter, Table},
            Input,
        },
        controls::{
            gear_testing::{give, reload},
            Mode,
        },
        mission::Start,
    };
    use crt_core::{character::CharacterOptions, Direction, Survivor};

    /// What the log says in both languages, the newest line first.
    fn told(game: &Session) -> [Vec<String>; 2] {
        [Language::Ko, Language::En].map(|language| {
            let rows = game.history.rows();
            rows.map(|(_, it)| it.message.text(language).to_owned())
                .collect()
        })
    }

    /// A new game outdoors, where the ground can be dug.
    fn field() -> Session<'static> {
        let (data, maps) = checkout();
        let options = CharacterOptions {
            location: Some("sloc_field".into()),
            map_start: true,
            freeform: true,
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            scenario_world: true,
            frontier_spawns: Some(false),
            seed: Some(42),
            character: Some(&options),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        Session::new(start.build(data, Some(maps)).unwrap())
    }

    /// Give the tools and find a way to a square that takes the mine, buried
    /// or not.
    fn mined(mut game: Session<'static>, bury: bool) -> (Session<'static>, u64, Direction) {
        let mine = give(&mut game, "landmine");
        if bury {
            give(&mut game, "shovel");
        }
        let world = &game.mission.world;
        let way = Direction::ALL.into_iter().find(|&way| {
            let at = world.player().neighbor(way).unwrap();
            let rows = world.trap_choices(at);
            let mut own = rows.iter().filter(|row| row.instance == mine);
            own.any(|row| row.buried == bury && row.blocked.is_none())
        });
        (game, mine, way.expect("a free square"))
    }

    /// What: the key that uses a land mine asks for the square at once, a
    /// direction sets it, the menu gives way to the map, and the log has BN's
    /// words. Why: BN places a trap with `a`, not in a building menu. How: use
    /// the mine in a shelter, answer with the direction and reload.
    #[test]
    fn a_land_mine_is_set_from_the_use_menu() {
        let mut game = shelter();
        let second = give(&mut game, "landmine");
        let (mut game, mine, way) = mined(game, false);
        let at = game.mission.world.player().neighbor(way).unwrap();
        game.activate_item(mine).unwrap();
        assert!(game.choosing_use_square());
        for language in [Language::Ko, Language::En] {
            let list = crate::view::uses::list(&game, &game.panel, language);
            let asked = language.text("어디에 놓습니까?", "Place land mine where?");
            assert!(list.title.contains(asked), "{}", list.title);
        }
        let before = game.mission.world.elapsed_moves();
        let mut table = Table::new(&game);
        let key = crate::controls::step_key(way);
        table.press(Input::Char(key), &mut game);
        let world = &game.mission.world;
        assert!(world.instance(mine).is_none());
        assert_eq!(world.known_trap(at).unwrap().id, "tr_landmine");
        assert!(world.elapsed_moves() > before);
        assert_eq!(game.mode, Mode::Move);
        let [ko, en] = told(&game);
        assert!(ko.contains(&"지뢰를 활성화시킵니다.".to_owned()), "{ko:?}");
        assert!(en.contains(&"You set the land mine.".to_owned()), "{en:?}");
        assert_same(&game, &reload(&game), "after a mine");
        // The square is taken now, and the own one never fits.
        for (at, ko, en) in [
            (at, "이미 함정이 설치되어", "It contains a trap already."),
            (game.mission.world.player(), "발등에", "at your feet"),
        ] {
            game.activate_item(second).unwrap();
            game.use_on_square(at).unwrap();
            assert_eq!(game.mode, Mode::Move);
            let said = told(&game);
            assert!(said[0][0].contains(ko), "{:?}", said[0][0]);
            assert!(said[1][0].contains(en), "{:?}", said[1][0]);
            assert!(game.mission.world.instance(second).is_some());
        }
    }

    /// What: with a shovel and soft ground the game asks whether to bury the
    /// mine, Yes buries it, and No and Esc set it in the open. Esc before that
    /// question, at the choice of the square, sets nothing. Why: BN's `query_yn`
    /// starts on No, and Esc is a key of No. How: start in a field and answer each way.
    #[test]
    fn a_shovel_asks_to_bury_the_mine() {
        let buried = ("tr_landmine_buried", "You bury the land mine.");
        let open = ("tr_landmine", "You set the land mine.");
        for (answer, (trap, words)) in [
            (&[Input::Char('y')][..], buried),
            (&[Input::Up, Input::Enter], buried),
            (&[Input::Char('n')], open),
            (&[Input::Enter], open),
            (&[Input::Esc], open),
        ] {
            let (mut game, mine, way) = mined(field(), true);
            let at = game.mission.world.player().neighbor(way).unwrap();
            let mut table = Table::new(&game);
            game.activate_item(mine).unwrap();
            table.press(Input::Esc, &mut game);
            assert!(!game.choosing_use_square());
            assert!(game.mission.world.instance(mine).is_some());
            game.activate_item(mine).unwrap();
            game.use_on_square(at).unwrap();
            assert!(game.mission.world.instance(mine).is_some());
            for language in [Language::Ko, Language::En] {
                let list = crate::view::uses::list(&game, &game.panel, language);
                let asked = language.text("지뢰를 묻습니까?", "Bury the land mine?");
                assert_eq!(list.title, asked);
                assert_eq!(list.rows.len(), 2);
                assert_eq!(list.escape, Some(language.text("아니오", "No")));
            }
            for &key in answer {
                table.press(key, &mut game);
            }
            assert_eq!(game.mission.world.known_trap(at).unwrap().id, trap);
            assert_eq!(told(&game)[1][0], words);
            assert_eq!(game.mode, Mode::Move);
            assert_same(&game, &reload(&game), "after the answer");
        }
    }
}
