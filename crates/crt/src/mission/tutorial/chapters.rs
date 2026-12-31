//! The chapters in their order. Each teaches what the later ones need.
use anyhow::{Context, Result};
use crt_core::{BodyPart, InjuryKind, World};

use super::{
    advanced::{ALONE, CRAFT, DARK, DRIVE, FIGHT, TRIGGER},
    Chapter, Goal, Scene, Spot, Words,
};

pub(crate) static CHAPTERS: &[Chapter] =
    &[DOOR, PACK, BODY, FIGHT, TRIGGER, DARK, CRAFT, DRIVE, ALONE];

pub(super) fn nothing(_: &mut World) -> Result<()> {
    Ok(())
}

pub(super) fn never(_: &Scene) -> Option<Words> {
    None
}

pub(super) fn give(world: &mut World, id: &str, count: usize) -> Result<()> {
    let kind = world.map().catalog().item_kind(id);
    let kind = kind.with_context(|| format!("missing {id}"))?;
    for _ in 0..count {
        world.give_starting_item(kind)?;
    }
    Ok(())
}

const FRONT_DOOR: Spot = [12, 12, 0];
const TABLE: Spot = [11, 5, 0];
const MAILBOX: Spot = [13, 19, 0];

const DOOR: Chapter = Chapter {
    id: "door",
    title: ["문밖으로", "Out the Door"],
    intro: [
        "아침입니다. 전화도 전기도 끊겼고 거리는 조용합니다. 집을 나설 때가 됐습니다.",
        "It is morning. The phones and the power are out, and the street is quiet. Time to leave the house.",
    ],
    outro: [
        "걷고, 살피고, 문을 여닫았습니다. 살아남는 일의 절반입니다.",
        "You walked, you looked, you minded the doors. That is half of staying alive.",
    ],
    ground: include_str!("door.json"),
    hour: 9,
    prepare: nothing,
    goals: &[
        Goal {
            id: "leave-room",
            text: ["침실에서 거실로 나가기", "Go from the bedroom to the living room"],
            how: [
                "방향키 <press_UP> <press_DOWN> <press_LEFT> <press_RIGHT>로 걷습니다. 지도에서 갈 곳을 한 번 누르면 길이 보이고, 다시 누르면 걸어갑니다.",
                "Walk with <press_UP> <press_DOWN> <press_LEFT> <press_RIGHT>. Or pick a square on the map to see the way, and pick it again to go.",
            ],
            hints: [
                [
                    "문으로 그대로 걸어가면 문이 열립니다. 침실 문은 오른쪽 벽에 있습니다.",
                    "Walk straight into a door to open it. The bedroom door is in the wall on the right.",
                ],
                [
                    "표시된 칸이 침실 문입니다. 그 문을 지나 오른쪽으로 한 칸 더 가세요.",
                    "The marked square is the bedroom door. Go through it and one square further right.",
                ],
            ],
            action: None,
            mark: Some(|_| Some([9, 7, 0])),
            after: &[],
            done: |s| !s.within([4, 3], [9, 9], 0),
        },
        Goal {
            id: "look",
            text: ["거실 탁자 위에 무엇이 있는지 살펴보기", "Look at what lies on the coffee table"],
            how: [
                "<press_look> 키를 누르고 커서를 탁자로 옮깁니다. 행동 메뉴에서 둘러보기를 고른 뒤 탁자를 눌러도 됩니다.",
                "Press <press_look> and move the cursor to the table. Or choose Look around in the action menu, then pick the table.",
            ],
            hints: [
                [
                    "둘러보기에는 시간이 들지 않습니다. 모르는 기호나 괴물이 보이면 먼저 살펴보세요.",
                    "Looking takes no time. When you see something you do not know, look first.",
                ],
                [
                    "표시된 칸이 탁자입니다. 커서를 그 칸에 올려놓으세요.",
                    "The marked square is the table. Put the cursor on it.",
                ],
            ],
            action: Some(|_| "look"),
            mark: Some(|_| Some(TABLE)),
            after: &[],
            done: |s| matches!(s.looks_at(), Some([11 | 12, 5, 0])),
        },
        Goal {
            id: "open",
            text: ["현관문 열기", "Open the front door"],
            how: [
                "문 쪽으로 걸어가거나, 문 옆에서 <press_open> 키를 누릅니다.",
                "Walk into the door, or press <press_open> beside it.",
            ],
            hints: [
                [
                    "현관은 거실 아래쪽 벽, 두 창문 사이에 있습니다.",
                    "The front door is in the lower wall of the living room, between the windows.",
                ],
                [
                    "표시된 칸이 현관문입니다. 바로 위 칸에서 아래로 걸어가세요.",
                    "The marked square is the front door. Stand right above it and walk down.",
                ],
            ],
            action: Some(|_| "open"),
            mark: Some(|_| Some(FRONT_DOOR)),
            after: &[],
            done: |s| s.terrain(FRONT_DOOR).is_some_and(|id| id != "t_door_c") || s.here()[1] > 12,
        },
        Goal {
            id: "outside",
            text: ["마당으로 나가기", "Step out into the yard"],
            how: [
                "열린 문을 지나 아래로 걸어갑니다.",
                "Go down through the open door.",
            ],
            hints: [
                [
                    "열린 문은 그냥 지나갈 수 있습니다.",
                    "You can walk through an open door.",
                ],
                [
                    "표시된 칸까지 걸어가세요.",
                    "Walk to the marked square.",
                ],
            ],
            action: None,
            mark: Some(|_| Some([12, 13, 0])),
            after: &["open"],
            done: |s| s.here()[1] >= 13,
        },
        Goal {
            id: "shut",
            text: ["밖에서 현관문 닫기", "Close the front door behind you"],
            how: [
                "문 바로 앞에서 <press_close> 키를 누르거나, 행동 메뉴에서 문 닫기를 고릅니다.",
                "Press <press_close> right in front of the door, or choose Close door in the action menu.",
            ],
            hints: [
                [
                    "닫힌 문은 시야와 소리를 막습니다. 쫓길 때는 문 하나가 목숨을 살립니다.",
                    "A closed door blocks sight and sound. When something chases you, a door can save your life.",
                ],
                [
                    "문틀에 서 있으면 닫히지 않습니다. 표시된 문에서 한 칸 떨어져 닫으세요.",
                    "It will not close while you stand in the doorway. Step one square away from the marked door.",
                ],
            ],
            action: Some(|_| "close"),
            mark: Some(|_| Some(FRONT_DOOR)),
            after: &["outside"],
            done: |s| s.terrain(FRONT_DOOR).is_some_and(|id| id != "t_door_o"),
        },
        Goal {
            id: "mailbox",
            text: ["길가 우편함까지 걸어가기", "Walk to the mailbox by the road"],
            how: [
                "멀리 갈 때는 지도에서 우편함을 두 번 누르는 편이 빠릅니다. 걷다가 위험이 보이면 저절로 멈춥니다.",
                "For a longer walk, pick the mailbox twice on the map. You stop by yourself when danger comes into view.",
            ],
            hints: [
                [
                    "우편함은 집 앞길 끝, 보도 옆에 있습니다.",
                    "The mailbox is at the end of the path, beside the sidewalk.",
                ],
                [
                    "표시된 칸이 우편함입니다. 그 옆까지 가세요.",
                    "The marked square is the mailbox. Go next to it.",
                ],
            ],
            action: None,
            mark: Some(|_| Some(MAILBOX)),
            after: &["outside"],
            done: |s| s.near(MAILBOX, 1),
        },
    ],
    lost: never,
};

const WARDROBE: Spot = [10, 5, 0];

const PACK: Chapter = Chapter {
    id: "pack",
    title: ["짐 꾸리기", "Packing Up"],
    intro: [
        "오래 떠나 있을 짐을 꾸립니다. 가방에는 지난밤 겁이 나서 챙긴 벽돌이 가득합니다.",
        "You pack for a long time away. Your bag is full of bricks that you grabbed in a panic last night.",
    ],
    outro: [
        "들고 다닐 수 있는 만큼이 가진 것의 전부입니다. 무게와 부피는 늘 사이드바에 나옵니다.",
        "What you can carry is all you own. The sidebar always shows its weight and its volume.",
    ],
    ground: include_str!("pack.json"),
    hour: 9,
    prepare: |world| give(world, "brick", 4),
    goals: &[
        Goal {
            id: "bricks",
            text: ["가방 속 벽돌 네 개 버리기", "Drop the four bricks"],
            how: [
                "<press_drop> 키를 누르고 벽돌을 골라 확인합니다. 어느 목록이든 쓸 수 있는 키가 아래에 나오고, 누르거나 클릭해도 됩니다.",
                "Press <press_drop>, mark the bricks and confirm. Every list shows its keys at the bottom, and you can click them too.",
            ],
            hints: [
                [
                    "짐이 무거우면 느려지고 금세 지칩니다. 쓸모없는 물건부터 내려놓으세요.",
                    "A heavy load slows you down and tires you out. Get rid of what you do not need.",
                ],
                [
                    "벽돌 줄로 내려가 <press_RIGHT> 키를 누르면 네 개가 모두 표시됩니다. 그다음 Enter로 버립니다.",
                    "Go down to the bricks and press <press_RIGHT> to mark all four. Then press Enter to drop them.",
                ],
            ],
            action: Some(|_| "drop"),
            mark: None,
            after: &[],
            done: |s| s.carried("brick") == 0,
        },
        Goal {
            id: "backpack",
            text: ["옷장에서 배낭을 꺼내 메기", "Take the backpack from the wardrobe and wear it"],
            how: [
                "옷장 옆에서 <press_pickup> 키로 배낭을 줍고 <press_wear> 키로 멥니다. 방향을 물으면 옷장이 있는 쪽을 누르세요.",
                "Beside the wardrobe, press <press_pickup> to take the backpack and <press_wear> to wear it. When you are asked for a direction, pick the wardrobe.",
            ],
            hints: [
                [
                    "가방은 메고 있어야 물건이 들어갑니다. 손에 든 가방에는 자리가 없습니다.",
                    "A bag only holds things while you wear it. In your hands it is just another thing.",
                ],
                [
                    "표시된 칸이 옷장입니다. 바로 옆 칸까지 가세요.",
                    "The marked square is the wardrobe. Go right next to it.",
                ],
            ],
            action: Some(|s| match s.lying("backpack") {
                Some(_) => "pickup",
                None => "wear",
            }),
            mark: Some(|s| s.lying("backpack").or(Some(WARDROBE))),
            after: &[],
            done: |s| s.wears("backpack"),
        },
        Goal {
            id: "coat",
            text: ["피코트 입기", "Put on the peacoat"],
            how: [
                "같은 옷장에 있습니다. 배낭처럼 <press_pickup> 키로 줍고 <press_wear> 키로 입습니다.",
                "It is in the same wardrobe. Take it with <press_pickup> and put it on with <press_wear>, just like the backpack.",
            ],
            hints: [
                [
                    "옷은 추위와 이빨을 막아 줍니다. 대신 껴입을수록 움직임이 둔해집니다.",
                    "Clothes keep out the cold and some of the teeth. But every layer makes you clumsier.",
                ],
                [
                    "표시된 칸에서 피코트를 집어 입으세요.",
                    "Take the peacoat from the marked square and put it on.",
                ],
            ],
            action: Some(|s| match s.lying("peacoat") {
                Some(_) => "pickup",
                None => "wear",
            }),
            mark: Some(|s| s.lying("peacoat")),
            after: &[],
            done: |s| s.wears("peacoat"),
        },
        Goal {
            id: "food",
            text: ["부엌에서 손전등과 콩 통조림 챙기기", "Take the flashlight and the canned beans from the kitchen"],
            how: [
                "손전등은 조리대에, 통조림은 식탁에 있습니다. 옆에 서서 <press_pickup> 키를 누르거나 그 칸을 누릅니다.",
                "The flashlight is on the counter, the beans are on the table. Stand beside them and press <press_pickup>, or pick the square.",
            ],
            hints: [
                [
                    "부엌은 침실 오른쪽입니다. 물건이 있는 칸은 그림이 다르게 보입니다.",
                    "The kitchen is to the right of the bedroom. You can see which squares have things on them.",
                ],
                [
                    "표시된 칸에 아직 챙기지 않은 것이 있습니다.",
                    "What you still need is on the marked square.",
                ],
            ],
            action: Some(|_| "pickup"),
            mark: Some(|s| s.lying("flashlight").or_else(|| s.lying("can_beans"))),
            after: &[],
            done: |s| s.carried("flashlight") > 0 && s.carried("can_beans") > 0,
        },
        Goal {
            id: "bat",
            text: ["현관 앞 야구 방망이를 손에 들기", "Wield the baseball bat by the front door"],
            how: [
                "방망이 옆에서 <press_wield> 키를 눌러 방망이를 고릅니다.",
                "Press <press_wield> beside the bat and choose it.",
            ],
            hints: [
                [
                    "무기는 가방이 아니라 손에 있어야 쓸 수 있습니다.",
                    "A weapon is only good in your hands, not in your bag.",
                ],
                [
                    "표시된 칸이 야구 방망이입니다.",
                    "The bat is on the marked square.",
                ],
            ],
            action: Some(|_| "wield"),
            mark: Some(|s| s.lying("bat")),
            after: &[],
            done: |s| s.wields("bat"),
        },
        Goal {
            id: "ready",
            text: ["짐을 다 챙겨 현관 밖으로 나가기", "Leave by the front door with everything"],
            how: [
                "<press_inventory> 키로 짐을 한 번 확인하고 현관문으로 나갑니다.",
                "Check your things with <press_inventory>, then go out the front door.",
            ],
            hints: [
                [
                    "현관은 왼쪽 아래 복도에 있습니다.",
                    "The front door is at the lower left, in the hall.",
                ],
                [
                    "표시된 칸이 현관문입니다.",
                    "The marked square is the front door.",
                ],
            ],
            action: Some(|_| "inventory"),
            mark: Some(|_| Some([9, 13, 0])),
            after: &["bricks", "backpack", "coat", "food", "bat"],
            done: |s| s.here()[1] >= 14,
        },
    ],
    lost: never,
};

const SHELF: Spot = [8, 12, 0];

const BODY: Chapter = Chapter {
    id: "body",
    title: ["몸 돌보기", "Looking After Yourself"],
    intro: [
        "해 질 무렵, 창문을 깨고 빈 산막에 들어왔습니다. 팔에서 피가 나고 배도 고프고 목도 마릅니다.",
        "At dusk you broke a window to get into this empty cabin. Your arm is bleeding, and you are hungry and thirsty.",
    ],
    outro: [
        "푹 자고 나니 몸이 한결 가볍습니다. 다친 곳은 자는 동안 아뭅니다.",
        "You feel much better after a good sleep. Wounds heal while you sleep.",
    ],
    ground: include_str!("body.json"),
    hour: 19,
    prepare: |world| {
        world.injure_with(BodyPart::ArmL, 18, InjuryKind::Cut)?;
        world.begin_needy(130, 360, 1400)
    },
    goals: &[
        Goal {
            id: "bandage",
            text: ["다친 왼팔에 붕대 감기", "Bandage your left arm"],
            how: [
                "아래쪽 찬장에서 <press_pickup> 키로 붕대를 줍고, <press_apply> 키를 눌러 다친 곳에 감습니다.",
                "Take the bandages from the cupboard with <press_pickup>, then press <press_apply> to put one on the wound.",
            ],
            hints: [
                [
                    "피가 나면 시간이 갈수록 약해집니다. 다른 일보다 붕대가 먼저입니다.",
                    "Bleeding makes you weaker all the time. Bandages come before everything else.",
                ],
                [
                    "붕대는 표시된 찬장에 있습니다. 바로 옆 칸까지 가세요.",
                    "The bandages are in the marked cupboard. Go right next to it.",
                ],
            ],
            action: Some(|s| match s.lying("bandages") {
                Some(_) => "pickup",
                None => "apply",
            }),
            mark: Some(|s| s.lying("bandages")),
            after: &[],
            done: |s| {
                let mut parts = s.world().injuries().into_iter().flat_map(|i| i.parts());
                parts.any(|(_, part)| part.bandaged)
            },
        },
        Goal {
            id: "painkiller",
            text: ["아스피린을 먹어 통증 줄이기", "Take an aspirin for the pain"],
            how: [
                "같은 찬장에 있습니다. <press_pickup> 키로 줍고 <press_eat> 키로 먹습니다.",
                "It is in the same cupboard. Take it with <press_pickup> and swallow it with <press_eat>.",
            ],
            hints: [
                [
                    "통증은 몸을 느리고 둔하게 만듭니다. 약효가 나기까지는 조금 걸립니다.",
                    "Pain makes you slow and clumsy. The pill needs a moment to work.",
                ],
                [
                    "표시된 칸의 아스피린을 먹으세요.",
                    "Take the aspirin from the marked square.",
                ],
            ],
            action: Some(|s| match s.lying("aspirin") {
                Some(_) => "pickup",
                None => "eat",
            }),
            mark: Some(|s| s.lying("aspirin").or(Some(SHELF))),
            after: &[],
            done: |s| s.painkilled(),
        },
        Goal {
            id: "drink",
            text: ["갈증이 가실 때까지 물 마시기", "Drink until you are no longer thirsty"],
            how: [
                "오른쪽 식탁에 물이 있습니다. <press_pickup> 키로 줍고 <press_eat> 키로 마십니다.",
                "There is water on the table to the right. Take it with <press_pickup> and drink it with <press_eat>.",
            ],
            hints: [
                [
                    "목마름은 배고픔보다 훨씬 빨리 사람을 죽입니다. 한 번으로 모자라면 더 마시세요.",
                    "Thirst kills much faster than hunger. If once is not enough, drink again.",
                ],
                [
                    "표시된 식탁의 물을 마시세요. 사이드바에서 갈증 표시가 사라지면 됩니다.",
                    "Drink the water on the marked table until the sidebar no longer says that you are thirsty.",
                ],
            ],
            action: Some(|s| match s.lying("water_clean") {
                Some(_) => "pickup",
                None => "eat",
            }),
            mark: Some(|s| s.lying("water_clean")),
            after: &[],
            done: |s| s.needs().is_some_and(|n| n.thirst < 40),
        },
        Goal {
            id: "eat",
            text: ["식탁 위 콩 통조림 먹기", "Eat the canned beans on the table"],
            how: [
                "식탁에 콩 통조림이 있습니다. <press_pickup> 키로 줍고 <press_eat> 키로 먹거나, 옆에 서서 바로 <press_eat> 키로 먹습니다.",
                "There is a can of beans on the table. Take it with <press_pickup> and eat it with <press_eat>, or stand beside it and eat it right away with <press_eat>.",
            ],
            hints: [
                [
                    "날것이나 상한 음식은 배탈을 냅니다. 밀봉된 통조림은 오래 두어도 상하지 않습니다.",
                    "Raw or rotten food makes you sick. Sealed cans keep their food fresh.",
                ],
                [
                    "표시된 식탁의 콩 통조림을 먹으세요.",
                    "Eat the canned beans on the marked table.",
                ],
            ],
            action: Some(|s| match s.lying("can_beans") {
                Some(_) => "pickup",
                None => "eat",
            }),
            mark: Some(|s| s.lying("can_beans")),
            after: &[],
            done: |s| s.needs().is_some_and(|n| n.stomach_kcal > 100),
        },
        Goal {
            id: "warm",
            text: ["침실 옷장의 겨울 코트 입기", "Put on the winter coat from the bedroom"],
            how: [
                "침실 옷장에서 <press_pickup> 키로 집습니다. 가방에 안 들어가면 바로 입을지 묻습니다. 가방에 넣었다면 <press_wear> 키로 입습니다.",
                "Take it from the wardrobe in the bedroom with <press_pickup>. If it does not fit in your bag, you are asked whether to wear it. From the bag, put it on with <press_wear>.",
            ],
            hints: [
                [
                    "추우면 몸이 굳고, 깊이 잠들지 못합니다. 밤에는 특히 그렇습니다.",
                    "The cold makes you stiff and keeps you from sleeping, above all at night.",
                ],
                [
                    "침실은 오른쪽 위 방입니다. 표시된 칸이 옷장입니다.",
                    "The bedroom is at the upper right. The marked square is the wardrobe.",
                ],
            ],
            action: Some(|s| match s.lying("coat_winter") {
                Some(_) => "pickup",
                None => "wear",
            }),
            mark: Some(|s| s.lying("coat_winter")),
            after: &[],
            done: |s| s.wears("coat_winter"),
        },
        Goal {
            id: "sleep",
            text: ["침대에 누워 푹 자기", "Get a good sleep in the bed"],
            how: [
                "침대 위에서 <press_sleep> 키를 누릅니다. 바로 잠들지 않아도 기다리면 잠이 옵니다.",
                "Stand on the bed and press <press_sleep>. It may take a while to fall asleep.",
            ],
            hints: [
                [
                    "바닥보다 침대가, 추운 곳보다 따뜻한 곳이 잠들기 쉽습니다.",
                    "It is easier to sleep in a bed than on the floor, and when you are warm.",
                ],
                [
                    "표시된 침대로 올라가 잠을 청하세요. 중간에 깨면 다시 자면 됩니다.",
                    "Get on the marked bed and try to sleep. If you wake up too early, sleep again.",
                ],
            ],
            action: Some(|_| "sleep"),
            mark: Some(|_| Some([14, 6, 0])),
            after: &["bandage"],
            done: |s| s.needs().is_some_and(|n| n.fatigue < 200),
        },
    ],
    lost: never,
};
