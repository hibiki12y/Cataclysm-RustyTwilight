//! Chapters 4-9: combat, firearms and throwing, darkness and stairs,
//! crafting and boarding up windows, driving, and a no-hint final run.
use anyhow::{Context, Result};
use crt_core::{Direction, Point, World};

use super::{
    chapters::{give, never, nothing},
    Chapter, Goal, Scene, Spot, Words,
};

const FIGHT_DOOR: Spot = [7, 12, 0];
const FIGHT_BAT: Spot = [5, 11, 0];
const FIGHT_ZOMBIE: Spot = [12, 12, 0];
const RANGE_TARGET: Spot = [12, 12, 0];
const RANGE_ROCKS: Spot = [5, 5, 0];
const DARK_STAIRS_DOWN: Spot = [15, 7, 0];
const DARK_STAIRS_UP: Spot = [15, 7, -1];
const DARK_KEY: Spot = [9, 12, -1];
const CRAFT_TABLE_WEST: Spot = [10, 10, 0];
const CRAFT_TABLE_EAST: Spot = [14, 10, 0];
const CRAFT_BENCH: Spot = [13, 8, 0];
const CRAFT_WINDOW: Spot = [12, 14, 0];
const DRIVE_CAR: Point = Point { x: 10, y: 12 };
const DRIVE_GOAL: Spot = [60, 12, 0];
const ALONE_HOME: Spot = [12, 20, 0];
/// Three game hours from 17:00 to 20:00 (nightfall).
const ALONE_LIMIT_MOVES: u64 = 3 * 3600 * 100;

/// Translate a coordinate of the starting tile `[x, y]` onto the active map.
fn tile_point(world: &World, x: u16, y: u16) -> Result<Point> {
    let origin = world.player();
    let [px, py, _] = world
        .map()
        .absolute_position(origin)
        .context("player has no absolute position")?;
    let [sx, sy, _] = world
        .scenario_origin()
        .context("tutorial has no scenario origin")?;
    let cx = sx * 24;
    let cy = sy * 24;
    let dx = (cx + i32::from(x)) - px;
    let dy = (cy + i32::from(y)) - py;
    Ok(Point {
        x: u16::try_from(i32::from(origin.x) + dx).context("x out of map")?,
        y: u16::try_from(i32::from(origin.y) + dy).context("y out of map")?,
    })
}

fn prepare_fight(world: &mut World) -> Result<()> {
    let z = tile_point(world, 12, 12)?;
    let hulk = tile_point(world, 19, 12)?;
    world.spawn_monster(z, "mon_zombie")?;
    world.spawn_monster(hulk, "mon_zombie_hulk")?;
    Ok(())
}

fn prepare_trigger(world: &mut World) -> Result<()> {
    give(world, "glock_19", 1)?;
    give(world, "glockmag", 1)?;
    give(world, "9mm", 2)?;
    let target = tile_point(world, 12, 12)?;
    world.spawn_monster(target, "mon_zombie_crawler")?;
    Ok(())
}

fn prepare_dark(world: &mut World) -> Result<()> {
    let lamp_kind = world
        .map()
        .catalog()
        .item_kind("flashlight")
        .context("missing flashlight")?;
    let cell_kind = world
        .map()
        .catalog()
        .item_kind("light_battery_cell")
        .context("missing light_battery_cell")?;
    let lamp = world.give_starting_item(lamp_kind)?;
    let cell = world.give_starting_item(cell_kind)?;
    let spare = world.give_starting_item(cell_kind)?;
    world.set_initial_charge(cell, 100)?;
    world.set_initial_charge(spare, 100)?;
    world.load_tool_cell(lamp, cell)?;
    Ok(())
}

fn prepare_drive(world: &mut World) -> Result<()> {
    let car = tile_point(world, DRIVE_CAR.x, DRIVE_CAR.y)?;
    world.spawn_vehicle("car", car, Direction::East, 80)?;
    Ok(())
}

fn prepare_alone(world: &mut World) -> Result<()> {
    let z = tile_point(world, 14, 8)?;
    world.spawn_monster(z, "mon_zombie")?;
    Ok(())
}

fn alone_lost(scene: &Scene) -> Option<Words> {
    (scene.world().elapsed_moves() >= ALONE_LIMIT_MOVES).then_some([
        "해가 졌습니다. 날이 어두워지기 전에 돌아오지 못했습니다. 이 장을 처음부터 다시 합니다.",
        "Night fell before you made it back. The chapter starts again.",
    ])
}

pub(super) const FIGHT: Chapter = Chapter {
    id: "fight",
    title: ["첫 싸움", "First Fight"],
    intro: [
        "울타리 친 마당 건너편에 좀비가 서 있습니다. 그 너머 닫힌 문 뒤에는 감당하기 어려운 괴물이 있습니다.",
        "A zombie stands across the fenced yard. Behind the closed door beyond it waits something you should not fight.",
    ],
    outro: [
        "지형을 이용해 싸우고, 숨을 고르고, 이길 수 없는 적은 문으로 막았습니다.",
        "You fought over rough ground, caught your breath, and shut the door on a fight you cannot win.",
    ],
    ground: include_str!("fight.json"),
    hour: 10,
    prepare: prepare_fight,
    goals: &[
        Goal {
            id: "wield",
            text: ["야구 방망이나 무기를 손에 들기", "Wield a weapon"],
            how: [
                "옆 칸의 방망이를 줍고 <press_wield> 키로 손에 듭니다. 주머니칼을 들어도 됩니다.",
                "Pick up the bat beside you and wield it with <press_wield>. Your pocket knife works too.",
            ],
            hints: [
                [
                    "맨주먹보다 무기가 훨씬 세고 팔도 덜 지칩니다.",
                    "A weapon hits much harder than your fists.",
                ],
                [
                    "표시된 칸의 방망이를 집어 <press_wield> 키로 손에 드세요.",
                    "Take the bat on the marked square and wield it with <press_wield>.",
                ],
            ],
            action: Some(|s| match s.lying("bat") {
                Some(_) => "pickup",
                None => "wield",
            }),
            mark: Some(|s| s.lying("bat").or(Some(FIGHT_BAT))),
            after: &[],
            done: |s| s.wields_any(),
        },
        Goal {
            id: "kill",
            text: ["덤불을 사이에 두고 좀비 쓰러뜨리기", "Defeat the zombie across the shrubs"],
            how: [
                "덤불 바로 앞에서 기다렸다가 좀비가 덤불을 밟았을 때 방향키로 공격하세요.",
                "Wait right in front of the shrubs and strike with the arrow keys when the zombie steps into them.",
            ],
            hints: [
                [
                    "덤불이나 창틀을 밟은 적은 느려져 여러 번 때릴 수 있습니다.",
                    "An enemy standing in shrubs or a window frame is slowed, giving you extra hits.",
                ],
                [
                    "오른쪽 마당 덤불 너머의 좀비에게 다가가 공격하세요.",
                    "Walk up to the shrubs in the yard and hit the zombie.",
                ],
            ],
            action: None,
            mark: Some(|_| Some(FIGHT_ZOMBIE)),
            after: &["wield"],
            done: |s| s.world().survivor_kills() >= 1,
        },
        Goal {
            id: "breathe",
            text: ["잠시 쉬어 숨 고르기", "Catch your breath"],
            how: [
                "<press_pause> 키로 잠시 기다리면 지구력이 돌아옵니다.",
                "Wait in place with <press_pause> until your stamina recovers.",
            ],
            hints: [
                [
                    "지구력이 떨어지면 느려지고 빗나갑니다. 다음 적을 만나기 전에 숨을 고르세요.",
                    "Low stamina makes you slow and sloppy. Recover before the next fight.",
                ],
                [
                    "제자리에서 <press_pause> 키를 눌러 지구력이 가득 찰 때까지 쉬세요.",
                    "Press <press_pause> until your stamina bar is full again.",
                ],
            ],
            action: Some(|_| "pause"),
            mark: None,
            after: &["kill"],
            done: |s| s.stamina_full(),
        },
        Goal {
            id: "escape",
            text: ["안전실로 물러나 문 닫기", "Retreat to the safe room and close the door"],
            how: [
                "동쪽 창문 너머 괴물은 지금 이길 수 없습니다. 왼쪽 안전실로 돌아와 <press_close> 키로 문을 닫으세요.",
                "The hulk behind the east window is too strong to fight. Step back into the west safe room and close the door with <press_close>.",
            ],
            hints: [
                [
                    "모든 싸움을 이길 필요는 없습니다. 피하고 문을 닫는 것도 생존입니다.",
                    "You do not have to win every fight. Backing off and shutting a door saves your life.",
                ],
                [
                    "표시된 안전실 문 안으로 들어가 <press_close> 키로 닫으세요.",
                    "Go inside the marked safe room door and close it with <press_close>.",
                ],
            ],
            action: Some(|_| "close"),
            mark: Some(|_| Some(FIGHT_DOOR)),
            after: &["kill"],
            done: |s| s.here()[0] <= 6 && s.terrain(FIGHT_DOOR) == Some("t_door_c"),
        },
    ],
    lost: never,
};

pub(super) const TRIGGER: Chapter = Chapter {
    id: "trigger",
    title: ["방아쇠", "Pull the Trigger"],
    intro: [
        "콘크리트 사격장에 섰습니다. 빈 권총과 빈 탄창, 9mm 탄약, 그리고 던질 돌이 준비되어 있습니다.",
        "You stand at a concrete firing range with an empty pistol, an empty magazine, 9mm rounds, and rocks to throw.",
    ],
    outro: [
        "장전하고, 조준하고, 멀리 던졌습니다. 싸움이 붙기 전에 먼저 손쓸 수 있습니다.",
        "You loaded, aimed, and threw. Now you can act before a fight reaches arm's length.",
    ],
    ground: include_str!("trigger.json"),
    hour: 10,
    prepare: prepare_trigger,
    goals: &[
        Goal {
            id: "reload",
            text: ["권총을 들고 탄창 채워 장전하기", "Wield the pistol, fill its magazine, and load it"],
            how: [
                "<press_wield> 키로 글록 19를 들고, 소지품에서 재장전으로 탄창을 채워 넣으세요.",
                "Wield the Glock 19 with <press_wield>, then reload the magazine and pistol from your inventory.",
            ],
            hints: [
                [
                    "탄창식 총은 탄창에 탄을 넣은 뒤 총에 끼워야 쏠 수 있습니다.",
                    "Magazine-fed guns need rounds in the magazine before loading the gun.",
                ],
                [
                    "<press_inventory> 키로 글록 탄창과 글록 19를 차례로 장전하세요.",
                    "Open <press_inventory> to load the Glock magazine first, then load it into the Glock 19.",
                ],
            ],
            action: Some(|s| match s.wields("glock_19") {
                false => "wield",
                true => "inventory",
            }),
            mark: None,
            after: &[],
            done: |s| s.loaded_rounds() > 0,
        },
        Goal {
            id: "shoot",
            text: ["표적 좀비를 조준해 맞히기", "Aim at the target zombie and hit it"],
            how: [
                "<press_fire> 키로 조준을 열고, 표적을 골라 쏩니다.",
                "Press <press_fire> to aim, pick the target, and fire.",
            ],
            hints: [
                [
                    "서두르지 않고 조준하면 명중률이 크게 올라갑니다.",
                    "Taking a moment to aim sharply improves your chance to hit.",
                ],
                [
                    "표시된 좀비를 향해 <press_fire> 키로 쏘세요.",
                    "Aim at the marked zombie with <press_fire> and shoot.",
                ],
            ],
            action: Some(|_| "fire"),
            mark: Some(|_| Some(RANGE_TARGET)),
            after: &["reload"],
            done: |s| s.shot_hit(),
        },
        Goal {
            id: "throw",
            text: ["위쪽 칸에서 돌을 집어 멀리 던지기", "Pick up a rock in the north lane and throw it far"],
            how: [
                "위쪽 통로 선반의 돌을 줍고 <press_throw> 키로 구덩이 너머로 던집니다.",
                "Take a rock from the north lane and press <press_throw> to toss it past the pits.",
            ],
            hints: [
                [
                    "던지기는 소리가 거의 나지 않고, 총알이 없어도 멀리 닿습니다.",
                    "Throwing is quiet and reaches past arm's length when you have no ammo.",
                ],
                [
                    "표시된 칸의 돌을 집어 오른쪽 구덩이 너머(x >= 9)로 던지세요.",
                    "Pick up a rock on the marked square and throw it past the pits to the east.",
                ],
            ],
            action: Some(|s| match s.carried("rock") {
                0 => "pickup",
                _ => "throw",
            }),
            mark: Some(|_| Some(RANGE_ROCKS)),
            after: &[],
            done: |s| s.thrown_beyond("rock", 9),
        },
    ],
    lost: never,
};

pub(super) const DARK: Chapter = Chapter {
    id: "dark",
    title: ["어둠 속으로", "Into the Dark"],
    intro: [
        "밤이 깊어 지하실이 한 치 앞도 보이지 않습니다. 충전된 손전등과 여분 배터리를 챙겼습니다.",
        "It is late at night and the basement is pitch dark. You have a charged flashlight and a spare battery.",
    ],
    outro: [
        "불을 켜고 지하에서 열쇠 카드를 찾아 무사히 올라왔습니다.",
        "You lit the way, found the keycard below, and climbed back out.",
    ],
    ground: include_str!("dark.json"),
    hour: 23,
    prepare: prepare_dark,
    goals: &[
        Goal {
            id: "light",
            text: ["손전등 켜기", "Turn on the flashlight"],
            how: [
                "<press_apply> 키를 눌러 손전등을 켭니다.",
                "Press <press_apply> and choose the flashlight to turn it on.",
            ],
            hints: [
                [
                    "어둠 속에서는 시야가 한 칸으로 줄고, 계단 아래 무엇이 있는지 모릅니다.",
                    "In the dark you can barely see a step ahead of you.",
                ],
                [
                    "<press_apply> 키로 소지품의 손전등을 켜세요.",
                    "Use <press_apply> to switch on the flashlight in your bag.",
                ],
            ],
            action: Some(|_| "apply"),
            mark: None,
            after: &[],
            done: |s| s.world().carries_light(),
        },
        Goal {
            id: "down",
            text: ["계단으로 지하실 내려가기", "Go down the stairs into the basement"],
            how: [
                "계단 위에 서서 <press_LEVEL_DOWN> 키를 누릅니다.",
                "Stand on the stairs and press <press_LEVEL_DOWN> to go down.",
            ],
            hints: [
                [
                    "내려가는 계단은 `>` 모양입니다.",
                    "Downward stairs look like `>`.",
                ],
                [
                    "표시된 계단 위에서 <press_LEVEL_DOWN> 키를 누르세요.",
                    "Stand on the marked stairs and press <press_LEVEL_DOWN>.",
                ],
            ],
            action: None,
            mark: Some(|_| Some(DARK_STAIRS_DOWN)),
            after: &[],
            done: |s| s.here()[2] == -1,
        },
        Goal {
            id: "key",
            text: ["지하실에서 과학 ID 카드 찾기", "Find the science ID card in the basement"],
            how: [
                "탁자 위에서 <press_pickup> 키로 ID 카드를 줍습니다.",
                "Pick up the science ID card from the table with <press_pickup>.",
            ],
            hints: [
                [
                    "손전등 불빛을 비추며 왼쪽 탁자를 살펴보세요.",
                    "Search the table to the west by flashlight.",
                ],
                [
                    "표시된 탁자에 ID 카드가 있습니다.",
                    "The ID card lies on the marked table.",
                ],
            ],
            action: Some(|_| "pickup"),
            mark: Some(|_| Some(DARK_KEY)),
            after: &["down"],
            done: |s| s.carried("id_science") > 0,
        },
        Goal {
            id: "up",
            text: ["계단으로 다시 올라오기", "Climb back up the stairs"],
            how: [
                "올라가는 계단 `<` 위에서 <press_LEVEL_UP> 키를 누릅니다.",
                "Stand on the `<` stairs and press <press_LEVEL_UP> to climb back up.",
            ],
            hints: [
                [
                    "내려온 자리에 올라가는 계단이 있습니다.",
                    "The stairs back up are right where you came down.",
                ],
                [
                    "표시된 계단 위에서 <press_LEVEL_UP> 키를 누르세요.",
                    "Stand on the marked stairs and press <press_LEVEL_UP>.",
                ],
            ],
            action: None,
            mark: Some(|_| Some(DARK_STAIRS_UP)),
            after: &["down"],
            done: |s| s.here()[2] == 0,
        },
    ],
    lost: never,
};

pub(super) const CRAFT: Chapter = Chapter {
    id: "craft",
    title: ["손재주", "Handiwork"],
    intro: [
        "밝은 작업장에 책과 재료, 공구가 모두 모여 있습니다. 읽고, 뜯고, 만들고, 창문을 막아 봅시다.",
        "A bright workshop stocked with a book, materials, and tools. Read, take apart, craft, and board up a window.",
    ],
    outro: [
        "주변 물건을 다시 쓰고 창문을 막아 내 손으로 안전한 자리를 만들었습니다.",
        "You reused what you found and fortified a window to make a safe place of your own.",
    ],
    ground: include_str!("craft.json"),
    hour: 10,
    prepare: nothing,
    goals: &[
        Goal {
            id: "read",
            text: ["목공 잡지 읽어 제작 기술 익히기", "Read the carpentry magazine to learn fabrication"],
            how: [
                "왼쪽 탁자의 잡지를 줍고 <press_read> 키로 읽습니다.",
                "Pick up the magazine on the west table and read it with <press_read>.",
            ],
            hints: [
                [
                    "책은 전투 없이 기술을 올리고 새로운 제작법을 알려 줍니다.",
                    "Books raise your skills and teach recipes without fighting.",
                ],
                [
                    "표시된 탁자의 잡지를 집어 <press_read> 키로 읽으세요.",
                    "Take the magazine from the marked table and read it with <press_read>.",
                ],
            ],
            action: Some(|s| match s.lying("mag_carpentry") {
                Some(_) => "pickup",
                None => "read",
            }),
            mark: Some(|s| s.lying("mag_carpentry").or(Some(CRAFT_TABLE_WEST))),
            after: &[],
            done: |s| s.world().skill("fabrication") >= 1,
        },
        Goal {
            id: "disassemble",
            text: ["천 시트를 분해해 헝겊과 실 얻기", "Disassemble the sheet for rags and thread"],
            how: [
                "같은 탁자의 시트를 줍고 <press_inventory> 키 메뉴에서 분해를 고르세요.",
                "Take the sheet from the same table and disassemble it from <press_inventory>.",
            ],
            hints: [
                [
                    "당장 쓸모없는 물건도 분해하면 귀중한 재료가 됩니다.",
                    "Taking apart everyday things gives useful crafting parts.",
                ],
                [
                    "표시된 탁자의 시트를 분해하면 헝겊이 나옵니다.",
                    "Disassemble the sheet from the marked table to get rags.",
                ],
            ],
            action: Some(|s| match s.lying("sheet") {
                Some(_) => "pickup",
                None => "inventory",
            }),
            mark: Some(|s| s.lying("sheet").or(Some(CRAFT_TABLE_WEST))),
            after: &[],
            done: |s| s.carried_or_lying("rag"),
        },
        Goal {
            id: "craft",
            text: ["나뭇가지와 칼로 몽둥이 만들기", "Craft a cudgel from a stick and a knife"],
            how: [
                "오른쪽 탁자의 막대기와 주머니칼을 챙기고 <press_craft> 키로 몽둥이를 만듭니다.",
                "Take a stick and the pocket knife from the east table, then press <press_craft> to make a cudgel.",
            ],
            hints: [
                [
                    "제작 화면에서 이름으로 검색하면 필요한 재료와 도구가 바로 보입니다.",
                    "Search by name in the craft menu to see required tools and parts.",
                ],
                [
                    "표시된 탁자의 재료를 들고 <press_craft> 키로 몽둥이를 만드세요.",
                    "Grab the parts on the marked table and craft a cudgel with <press_craft>.",
                ],
            ],
            action: Some(|s| match s.carried("pockknife") {
                0 => "pickup",
                _ => "craft",
            }),
            mark: Some(|s| s.lying("stick").or(Some(CRAFT_TABLE_EAST))),
            after: &[],
            done: |s| s.carried_or_lying("cudgel"),
        },
        Goal {
            id: "board",
            text: ["남쪽 창문을 판자로 막기", "Board up the south window"],
            how: [
                "작업대의 망치와 못을 챙겨 각목이 쌓인 창문 옆으로 가세요. <press_construct> 키로 막으며, 주변 바닥 재료도 바로 씁니다.",
                "Take the hammer and nails from the workbench and stand beside the planks at the window. Press <press_construct> to board it up — nearby ground planks work too.",
            ],
            hints: [
                [
                    "판자로 막은 창문은 좀비의 눈과 진입을 잠시 막아 줍니다.",
                    "A boarded window hides you and slows intruders down.",
                ],
                [
                    "작업대 재료를 챙겨 표시된 창문 옆에서 <press_construct> 키를 누르세요.",
                    "Grab the workbench supplies and use <press_construct> on the marked window.",
                ],
            ],
            action: Some(|s| match s.carried("hammer") {
                0 => "pickup",
                _ => "construct",
            }),
            mark: Some(|s| match s.carried("hammer") {
                0 => s.lying("hammer").or(Some(CRAFT_BENCH)),
                _ => Some(CRAFT_WINDOW),
            }),
            after: &[],
            done: |s| s.terrain(CRAFT_WINDOW) == Some("t_window_boarded"),
        },
    ],
    lost: never,
};

pub(super) const DRIVE: Chapter = Chapter {
    id: "drive",
    title: ["시동", "Turn the Key"],
    intro: [
        "곧게 뻗은 도로 앞에 연료가 넉넉한 승용차가 서 있습니다. 올라타 시동을 걸고 끝까지 몰아 봅시다.",
        "A fueled car waits on a straight road. Climb in, start the engine, and drive it to the end.",
    ],
    outro: [
        "시동을 걸어 도로 끝까지 몰고 안전하게 멈췄습니다.",
        "You started the engine, drove down the road, and parked safely.",
    ],
    ground: include_str!("drive.json"),
    hour: 10,
    prepare: prepare_drive,
    goals: &[
        Goal {
            id: "board",
            text: ["운전석에 앉기", "Sit in the driver's seat"],
            how: [
                "표시된 운전석 칸으로 걸어가 <press_control_vehicle> 키를 한 번 눌러 시동을 걸고 운전대를 잡으세요.",
                "Step onto the marked seat and press <press_control_vehicle> once to take the wheel and start the engine.",
            ],
            hints: [
                [
                    "차량 조종은 운전석에 앉아 있을 때만 가능합니다.",
                    "You can only drive from a seat with controls.",
                ],
                [
                    "표시된 칸으로 이동해 <press_control_vehicle> 키를 한 번 누르세요. (기존 $ 콘솔에서는 b로 탑승합니다.)",
                    "Step onto the marked square and press <press_control_vehicle> once. (On the legacy $ console, press b to board.)",
                ],
            ],
            action: Some(|_| "control_vehicle"),
            mark: Some(|_| Some([10, 12, 0])),
            after: &[],
            done: |s| s.world().boarded_vehicle().is_some(),
        },
        Goal {
            id: "start",
            text: ["시동 걸기", "Start the engine"],
            how: [
                "<press_control_vehicle> 키로 운전대를 잡았다면 시동이 이미 걸립니다. 꺼져 있다면 <press_control_vehicle> 메뉴에서 e(시동 켜기)를 고르세요.",
                "Pressing <press_control_vehicle> on the seat starts the engine automatically. If it is off, press <press_control_vehicle> then e to start it.",
            ],
            hints: [
                [
                    "시동이 걸려야 가속할 수 있습니다.",
                    "The engine must be running before you accelerate.",
                ],
                [
                    "<press_control_vehicle> 메뉴에서 시동 켜기를 고르세요.",
                    "Open <press_control_vehicle> and turn on the engine.",
                ],
            ],
            action: Some(|_| "control_vehicle"),
            mark: None,
            after: &["board"],
            done: |s| s.boarded_engine_on(),
        },
        Goal {
            id: "reach",
            text: ["도로 끝 우편함까지 몰기", "Drive to the mailbox at the end of the road"],
            how: [
                "↑/↓로 목표 속도를 정하고 <press_pause>로 한 턴씩 달리세요. ←/→로 방향을 틉니다. 대각선(7/9/1/3 또는 y/u/b/n)은 속도와 방향을 함께 바꿉니다. Space로 제동하세요.",
                "Set your target speed with ↑/↓. Press <press_pause> to drive one turn. Steer with ←/→, or use diagonals (7/9/1/3 or y/u/b/n) to change both. Brake with Space.",
            ],
            hints: [
                [
                    "도로는 동쪽으로 곧게 뻗어 있습니다. ↑를 두 번 누른 뒤 <press_pause>를 누르면 목표 속도까지 차츰 빨라집니다.",
                    "The road runs straight east. Press ↑ twice, then keep pressing <press_pause> to accelerate to the target.",
                ],
                [
                    "표시된 우편함 부근까지 동쪽으로 운전하세요.",
                    "Keep driving east until you reach the marked mailbox area.",
                ],
            ],
            action: None,
            mark: Some(|_| Some(DRIVE_GOAL)),
            after: &["start"],
            done: |s| s.boarded_vehicle_beyond(52),
        },
        Goal {
            id: "park",
            text: ["차를 세우고 내리기", "Stop the car and get out"],
            how: [
                "Space로 제동하거나 ↓로 목표 속도를 0으로 맞추고 <press_pause>로 정차하세요. <press_control_vehicle> 메뉴에서 s(운전 중지)를 고른 뒤 방향 키로 내리세요.",
                "Brake with Space or set the target to 0 with ↓ and press <press_pause> until stopped. Open <press_control_vehicle>, choose s (Stop driving), then step out with a direction key.",
            ],
            hints: [
                [
                    "달리는 차나 시동이 켜진 상태에서는 안전하게 내릴 수 없습니다.",
                    "Stop the car and shut off the engine before stepping out.",
                ],
                [
                    "속도가 0이 되면 <press_control_vehicle> 메뉴에서 s(운전 중지)를 고르고 방향 키로 내리세요.",
                    "Once speed is 0, press <press_control_vehicle> then s (Stop driving), and step out.",
                ],
            ],
            action: Some(|_| "control_vehicle"),
            mark: None,
            after: &["reach"],
            done: |s| s.world().boarded_vehicle().is_none() && s.all_vehicles_stopped(),
        },
    ],
    lost: never,
};

pub(super) const ALONE: Chapter = Chapter {
    id: "alone",
    title: ["혼자서", "On Your Own"],
    intro: [
        "이제 설명 없이 스스로 해 봅니다. 해가 지기 전에 건너편 집에서 필요한 물건을 챙겨 출발점으로 돌아오세요.",
        "No hints this time. Gather the supplies from the house across the street and return to your starting spot before nightfall.",
    ],
    outro: [
        "모든 장을 마쳤습니다. 이제 당신만의 생존자를 만들어 진짜 세상으로 나설 준비가 됐습니다.",
        "You finished every chapter. You are ready to create your own survivor and step into the real world.",
    ],
    ground: include_str!("alone.json"),
    hour: 17,
    prepare: prepare_alone,
    goals: &[
        Goal {
            id: "food",
            text: ["콩 통조림 챙기기", "Bring canned beans"],
            how: ["스스로 해결하세요.", "Solve this on your own."],
            hints: [["", ""], ["", ""]],
            action: None,
            mark: None,
            after: &[],
            done: |s| s.carried("can_beans") > 0,
        },
        Goal {
            id: "bandage",
            text: ["붕대 챙기기", "Bring bandages"],
            how: ["스스로 해결하세요.", "Solve this on your own."],
            hints: [["", ""], ["", ""]],
            action: None,
            mark: None,
            after: &[],
            done: |s| s.carried("bandages") > 0,
        },
        Goal {
            id: "light",
            text: ["손전등 챙기기", "Bring a flashlight"],
            how: ["스스로 해결하세요.", "Solve this on your own."],
            hints: [["", ""], ["", ""]],
            action: None,
            mark: None,
            after: &[],
            done: |s| s.carried("flashlight") > 0,
        },
        Goal {
            id: "weapon",
            text: ["야구 방망이 챙기기", "Bring a baseball bat"],
            how: ["스스로 해결하세요.", "Solve this on your own."],
            hints: [["", ""], ["", ""]],
            action: None,
            mark: None,
            after: &[],
            done: |s| s.carried("bat") > 0,
        },
        Goal {
            id: "return",
            text: ["해 지기 전에 출발점으로 돌아오기", "Return to the starting spot before dark"],
            how: ["스스로 해결하세요.", "Solve this on your own."],
            hints: [["", ""], ["", ""]],
            action: None,
            mark: None,
            after: &["food", "bandage", "light", "weapon"],
            done: |s| s.near(ALONE_HOME, 2),
        },
    ],
    lost: alone_lost,
};
