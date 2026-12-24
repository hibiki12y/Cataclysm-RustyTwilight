//! BN's Lua data tables, reached with the keys that a player presses. The mod
//! is a real one, read from a folder and run in the session.
use crt_core::{
    community::NpcAction,
    mods::{LuaRuntime, ModIndex},
    overmap::RegionCoord,
    Catalog, Direction, MapLibrary, MapSpec, Point, Survivor, World,
};
use serde_json::json;
use std::{fs, path::Path, sync::OnceLock};
use unicode_width::UnicodeWidthStr;

use crate::{
    client::tests::checkout,
    controls::{Mode, Session},
    mission::Start,
    view::{Language, View},
};

const MOD: &str = r#"
game.examine_functions["PLUMBING_SHOWER_EXAMINE"] = function(p)
    gdebug.log_info(table.concat({
        "examine", tostring(p.user:is_avatar()), p.pos.x, p.pos.y, p.terrain:str(),
        p.furniture:str(),
    }, " "))
    p.user:assign_lua_activity({
        type = ActivityTypeId.new("ACT_WASH"),
        duration = TimeDuration.from_turns(3),
        name = "washing",
        on_turn = "wash_turn",
        on_finish = "wash_done",
        pos = p.pos,
        data = { soap = "none" },
    })
end
game.activity_functions.wash_turn = function(p)
    local store = game.mod_storage[game.current_mod]
    store.turns = (store.turns or 0) + 1
end
game.activity_functions.wash_done = function(p)
    local store = game.mod_storage[game.current_mod]
    gdebug.log_info(table.concat({
        "done", p.name, p.data.soap, p.activity.id, store.turns, p.pos.x,
    }, " "))
end
game.dialogue_functions["TALK_EVAC_MERCHANT_PLANS"] = function(p)
    gdebug.log_info("line " .. p.next_topic .. " " .. p.npc:get_name())
    return "TALK_EVAC_MERCHANT_BACKGROUND"
end
game.dialogue_functions["TALK_EVAC_MERCHANT_WORLD"] = function()
    return "TALK_NOBODY_HAS_THIS"
end
game.recipe_functions.pointy_stick = {
    on_craft = function(p)
        gdebug.log_info("craft " .. tostring(p.crafter:is_avatar()) .. " " .. p.batch_size)
    end,
}
game.add_hook("on_elevator_try_use", function(p)
    local store = game.mod_storage[game.current_mod]
    store.rides = (store.rides or 0) + 1
    gdebug.log_info(table.concat({
        "lift", tostring(p.player:is_avatar()), p.om_terrain, p.pos.z,
    }, " "))
    return { allowed = store.rides > 1 }
end)
"#;

/// The game's data with one mod that runs `MOD`. A campaign takes Lua only
/// from the mod list that loaded its data, so both come from one folder.
fn modded() -> &'static (Catalog, MapLibrary, LuaRuntime) {
    static DATA: OnceLock<(Catalog, MapLibrary, LuaRuntime)> = OnceLock::new();
    DATA.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("crt-lua-tables-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let real = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        copy(&real, &dir.join("json"));
        let mods = dir.join("mods");
        for (id, info) in [
            (
                "bn",
                json!({"type":"MOD_INFO","id":"bn","name":"core","core":true,"path":"../../json"}),
            ),
            (
                "tables",
                json!({"type":"MOD_INFO","id":"tables","name":"tables","dependencies":["bn"],
                       "lua_api_version":2}),
            ),
        ] {
            fs::create_dir_all(mods.join(id)).unwrap();
            fs::write(
                mods.join(id).join("modinfo.json"),
                json!([info]).to_string(),
            )
            .unwrap();
        }
        fs::write(mods.join("tables/main.lua"), MOD).unwrap();
        let (data, maps) = ModIndex::discover(&mods)
            .unwrap()
            .resolve(&["tables"])
            .unwrap()
            .load_with_start_maps()
            .unwrap();
        let runtime = data.start_lua(&["tables"]).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        (data, maps, runtime)
    })
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn campaign_for(quest_id: Option<&'static str>) -> Session<'static> {
    let (data, maps, runtime) = modded();
    let start = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        quest_id,
        ..Default::default()
    };
    let mut mission = start.build(data, Some(maps)).unwrap();
    mission.world.enable_lua(runtime).unwrap();
    Session::new(mission)
}

fn campaign() -> Session<'static> {
    campaign_for(None)
}

/// Stand in a room with a shower of the game's data in the east.
fn washroom(game: &mut Session<'static>) {
    let (data, ..) = modded();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", "..S..", "....."],
        "fill_ter": "t_floor",
        "furniture": {"S": "f_shower"}
    }))
    .unwrap();
    let at = Point { x: 1, y: 1 };
    let room = World::new(spec.build(data).unwrap(), at).unwrap();
    game.mission
        .world
        .enter_zone_at("lua_washroom", Some(room), at)
        .unwrap();
}

fn said(game: &Session) -> Vec<String> {
    let world = &game.mission.world;
    world.lua_messages().map(str::to_owned).collect()
}

fn fits(game: &Session, wanted: [&str; 2]) {
    for (language, wanted) in [Language::Ko, Language::En].into_iter().zip(wanted) {
        for (columns, rows) in [(56, 21), (80, 24)] {
            let view = View {
                language,
                color: false,
            };
            let screen = view.screen(game, columns, rows).render(false);
            assert!(screen.contains(wanted), "{screen}");
            assert!(screen.lines().all(|line| line.width() <= columns.into()));
        }
    }
}

/// What: examining furniture with `lua:NAME` runs the mod's entry, and the
/// activity that it assigns takes its turns, calls `on_turn` in each and
/// `on_finish` once. How: choose the examine row of the homestead menu, then
/// replay the recorded keys in a second game.
#[test]
fn examining_runs_the_mod_and_its_activity() {
    let mut game = campaign();
    washroom(&mut game);
    game.key('|').unwrap();
    assert_eq!(game.mode, Mode::Homestead);
    fits(&game, ["; 모드 조사", "; examine (mod)"]);
    game.key(';').unwrap();
    game.key('6').unwrap();
    let before = game.mission.world.elapsed_moves();
    game.key('.').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), before + 300);
    assert_eq!(
        said(&game),
        [
            "tables: examine true 2 1 t_floor f_shower",
            "tables: done washing none ACT_WASH 3 2",
        ]
    );
    let mut copy = campaign();
    washroom(&mut copy);
    copy.replay(game.commands()).unwrap();
    assert_eq!(said(&copy), said(&game));
    assert_eq!(
        copy.mission.world.elapsed_moves(),
        game.mission.world.elapsed_moves()
    );
}

/// What: without a mod the menu has no examine row and its key does nothing.
#[test]
fn without_a_mod_there_is_no_examine_row() {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    game.key('|').unwrap();
    assert!(game.key(';').is_err());
}

fn beside_merchant() -> (Session<'static>, u32) {
    let mut game = campaign();
    let at = game.mission.world.player();
    let id = Direction::ALL
        .into_iter()
        .filter_map(|d| at.neighbor(d))
        .find_map(|at| game.mission.world.spawn_npc("evac_merchant", at).ok())
        .expect("a free square beside the player");
    game.open_panel("talk").unwrap();
    game.pick("talk", id.into(), '.').unwrap();
    (game, id)
}

/// Say the reply that starts with `text`.
fn say(game: &mut Session<'static>, text: &str) {
    let list = crate::view::panels::current(game, Language::En).unwrap();
    let row = list.rows.iter().find(|r| r.cells[0].contains(text));
    let row = row.unwrap_or_else(|| panic!("{:#?}", list.rows)).id;
    game.pick("talk", row, '.').unwrap();
}

/// What: the reply that a player chooses calls the entry of the topic that it
/// leads to, and a returned topic is where the talk goes. A topic that nobody
/// has is reported and the talk goes on as written. How: talk to a merchant of
/// the data and read the open topic.
#[test]
fn a_chosen_line_runs_the_mod_and_can_change_the_topic() {
    let (mut game, id) = beside_merchant();
    say(&mut game, "What are you doing here?");
    let view = game.mission.world.conversation(id).unwrap();
    assert_eq!(view.topic, "TALK_EVAC_MERCHANT_BACKGROUND");
    let name = game.mission.world.npc(id).unwrap().name.clone();
    assert_eq!(
        said(&game),
        [format!("tables: line TALK_EVAC_MERCHANT_PLANS {name}")]
    );
    let (mut game, id) = beside_merchant();
    say(&mut game, "outside world");
    let view = game.mission.world.conversation(id).unwrap();
    assert_eq!(view.topic, "TALK_EVAC_MERCHANT_WORLD");
    assert!(
        said(&game)[0].contains("TALK_NOBODY_HAS_THIS"),
        "{:?}",
        said(&game)
    );
}

/// What: an elevator asks `on_elevator_try_use`; a refusal moves nobody, costs
/// no time and keeps what the mod said and stored. How: ride the Hub elevator
/// with `[` twice; the mod lets the second ride pass.
#[test]
fn a_mod_can_refuse_the_elevator() {
    let mut game = campaign_for(Some("MISSION_ROBOFAC_INTERCOM_3"));
    let (data, ..) = modded();
    let region = RegionCoord::new(2, 0);
    let site = &game.mission.campaign.as_ref().unwrap().field_route[&region];
    game.mission
        .world
        .give_starting_item(data.item_kind("template_photonics").unwrap())
        .unwrap();
    for action in [
        NpcAction::Accept,
        NpcAction::Complete {
            skills: Default::default(),
        },
    ] {
        game.mission.world.interact_npc(1, action).unwrap();
    }
    let at = Point { x: 39, y: 20 };
    let ground = Some(site.fresh(0).unwrap());
    let world = &mut game.mission.world;
    world.enter_zone_at(&region.zone_id(), ground, at).unwrap();
    world.populate_residents(site.sections(0), 42).unwrap();
    if world.vehicles_enabled() {
        world
            .populate_vehicle_sections(site.sections(0), 42)
            .unwrap();
    }
    let before = game.mission.world.elapsed_moves();
    game.key('[').unwrap();
    assert_eq!(game.mission.world.elevation(), 0);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    let heard = said(&game);
    assert!(heard[0].starts_with("tables: lift true "), "{heard:?}");
    assert!(
        heard[1].ends_with("The elevator does not respond."),
        "{heard:?}"
    );
    game.key('[').unwrap();
    assert_eq!(game.mission.world.elevation(), -2);
    assert_eq!(said(&game).len(), 3);
}

/// What: finishing a recipe calls its `on_craft` with the crafter and the
/// batch. How: wield a knife beside sticks and craft two pointed sticks with
/// the craft call that the craft menu makes.
#[test]
fn finishing_a_recipe_tells_the_mod() {
    let mut game = campaign();
    washroom(&mut game);
    let (data, ..) = modded();
    let world = &mut game.mission.world;
    let knife = world
        .give_starting_item(data.item_kind("pockknife").unwrap())
        .unwrap();
    world.wield_starting_item(knife).unwrap();
    world
        .place_item_by_id(Point { x: 1, y: 0 }, "stick", 3)
        .unwrap();
    let recipes = data.recipe_catalog().unwrap();
    world.craft(recipes, "pointy_stick", 2).unwrap();
    assert_eq!(said(&game), ["tables: craft true 2"]);
}
