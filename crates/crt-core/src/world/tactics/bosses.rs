//! Boss and breather special attacks (`C10:bosses`, `src/monattack.cpp`):
//! `JACKSON`, `DANCE`, `DARKMAN`, and `BREATHE`.

use super::named::{always, declared, AttackText, Handles, NamedAttack, Performed, Plan, Turn};
use super::{distance, World};
use crate::world::ailments::Dose;
use crate::world::gates;
use crate::world::lifecycle::{BirthCause, Newborn, Side};
use crate::{MonsterAttitude, Point};

/// Birth cause for shadows split off by `mattack::darkman`.
pub(in crate::world) static DARKMAN_SHADOW: BirthCause = BirthCause {
    name: "darkman_shadow",
    wave: gates::COMBAT_BOSS_POWERS,
    body_only: false,
    allows: |_, birth| birth.kind == "mon_shadow" && birth.maker.is_some(),
    shape: |_, _| {},
};

/// Birth cause for breathers spawned by `mattack::breathe`.
pub(in crate::world) static BREATHE_SPAWN: BirthCause = BirthCause {
    name: "breathe_spawn",
    wave: gates::COMBAT_BOSS_POWERS,
    body_only: false,
    allows: |_, birth| birth.kind == "mon_breather" && birth.maker.is_some(),
    shape: |_, _| {},
};

/// BN `mattack::jackson`: converts other `ZOMBIE` monsters into
/// `mon_zombie_dancer` until Jackson dies.
pub(super) const JACKSON: NamedAttack = NamedAttack {
    handles: Handles::Id("JACKSON"),
    wave: gates::COMBAT_BOSS_POWERS,
    name: AttackText::new("춤추는 소집", "Zombie thriller"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_jackson,
    perform: perform_jackson,
    memory: None,
};

/// BN `mattack::dance`: emits one of ten dance lines when seen.
pub(super) const DANCE: NamedAttack = NamedAttack {
    handles: Handles::Id("DANCE"),
    wave: gates::COMBAT_BOSS_POWERS,
    name: AttackText::new("춤", "Dance"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_dance,
    perform: perform_dance,
    memory: None,
};

/// BN `mattack::darkman`: spawns a `mon_shadow`, applies `darkness` if
/// available, and whispers to the survivor.
pub(super) const DARKMAN: NamedAttack = NamedAttack {
    handles: Handles::Id("DARKMAN"),
    wave: gates::COMBAT_BOSS_POWERS,
    name: AttackText::new("어둠의 분신", "Split shadow"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_darkman,
    perform: perform_darkman,
    memory: None,
};

/// BN `mattack::breathe`: spawns a `mon_breather` if this is a breather hub or
/// stands within distance 3 of one.
pub(super) const BREATHE: NamedAttack = NamedAttack {
    handles: Handles::Id("BREATHE"),
    wave: gates::COMBAT_BOSS_POWERS,
    name: AttackText::new("호흡체 생성", "Spawn breather"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_breathe,
    perform: perform_breathe,
    memory: None,
};

const DANCE_LINES: [AttackText; 10] = [
    AttackText::new(
        "팔을 좌우로 흔듭니다!",
        "Swings its arms from side to side!",
    ),
    AttackText::new("화려한 발놀림을 선보입니다!", "Does some fancy footwork!"),
    AttackText::new("어깨를 으쓱합니다!", "Shrugs its shoulders!"),
    AttackText::new("제자리에서 빙글 돕니다!", "Spins in place!"),
    AttackText::new("바닥에 웅크립니다!", "Crouches on the ground!"),
    AttackText::new("좌우를 둘러봅니다!", "Looks left and right!"),
    AttackText::new("제자리에서 깡충 뜁니다!", "Jumps up and down!"),
    AttackText::new("팔을 위아래로 흔듭니다!", "Waves its arms up and down!"),
    AttackText::new(
        "주먹을 쥐고 발을 구릅니다!",
        "Clenches its fists and stomps!",
    ),
    AttackText::new("앞뒤로 몸을 흔듭니다!", "Rocks back and forth!"),
];

const DARKMAN_LINES: [AttackText; 7] = [
    AttackText::new("\"제발 그만해\"", "\"Stop it please\""),
    AttackText::new("\"우리를 도와줘\"", "\"Let us help you\""),
    AttackText::new("\"해칠 생각은 없어\"", "\"We wish you no harm\""),
    AttackText::new("\"두려워하지 마\"", "\"Do not fear\""),
    AttackText::new("\"도울 수 있어\"", "\"We can help you\""),
    AttackText::new("\"우리는 우호적이야\"", "\"We are friendly\""),
    AttackText::new("\"제발 그러지 마\"", "\"Please dont\""),
];

fn free_adjacent(world: &World<'_>, center: Point) -> Option<Point> {
    for dy in -1_i16..=1 {
        for dx in -1_i16..=1 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let (Some(x), Some(y)) = (
                center.x.checked_add_signed(dx),
                center.y.checked_add_signed(dy),
            ) else {
                continue;
            };
            let p = Point { x, y };
            let passable = world.map.at(p).is_some_and(|c| c.move_cost().is_some());
            let occupied = p == world.player
                || world.zombies.iter().any(|m| m.position == p)
                || world.npcs().any(|n| n.alive() && n.position == p);
            if passable && !occupied {
                return Some(p);
            }
        }
    }
    None
}

fn is_jackson_candidate(world: &World<'_>, index: usize) -> bool {
    let m = &world.zombies[index];
    let id = m.kind.id();
    if id == "mon_zombie_jackson" || id == "mon_zombie_dancer" {
        return false;
    }
    world
        .monster_definition(m.kind)
        .is_some_and(|def| def.species.contains("ZOMBIE"))
}

fn prepare_jackson(world: &World<'_>, _: &Turn<'_>) -> Option<Plan> {
    world.monster_definition(crate::ZombieKind::Dynamic("mon_zombie_dancer"))?;
    (0..world.zombies.len())
        .any(|i| is_jackson_candidate(world, i))
        .then(Plan::default)
}

fn perform_jackson(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let wave = world.wave();
    let data = world.map.catalog();
    let Some(dancer_def) = data.monster_definition("mon_zombie_dancer") else {
        return Performed::No;
    };
    let mut converted = false;
    for i in 0..world.zombies.len() {
        if !is_jackson_candidate(world, i) {
            continue;
        }
        world.zombies[i].transform(dancer_def);
        world.zombies[i].timers.boss_form = Some("mon_zombie_dancer".to_owned());
        world.zombies[i].restart_named_attacks(data, turn.now, wave);
        converted = true;
    }
    if !converted {
        return Performed::No;
    }
    let seen = world
        .monster_index(turn.slot)
        .is_some_and(|i| world.can_see(world.zombies[i].position));
    if seen {
        Performed::Saying(AttackText::new(
            "날카로운 비명을 지릅니다!",
            "Lets out a high-pitched cry!",
        ))
    } else {
        Performed::Yes
    }
}

fn prepare_dance(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let index = world.monster_index(turn.slot)?;
    world
        .can_see(world.zombies[index].position)
        .then(Plan::default)
}

fn perform_dance(world: &mut World<'_>, _: &Turn<'_>, _: &Plan) -> Performed {
    let pick = world.combat_state().rolls.below(DANCE_LINES.len() as u64) as usize;
    Performed::Saying(DANCE_LINES[pick].clone())
}

fn prepare_darkman(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let index = world.monster_index(turn.slot)?;
    let actor = &world.zombies[index];
    if actor.attitude(world.player) == MonsterAttitude::Friend {
        return None;
    }
    if distance(actor.position, world.player) > 40 {
        return None;
    }
    if !world.sees_survivor(actor, turn.now) {
        return None;
    }
    world.map.catalog().monster_definition("mon_shadow")?;
    let square = free_adjacent(world, actor.position)?;
    Some(Plan {
        cost: 10,
        target: None,
        square: Some(square),
    })
}

fn perform_darkman(world: &mut World<'_>, turn: &Turn<'_>, plan: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = plan
        .square
        .filter(|&p| world.map.at(p).is_some())
        .or_else(|| free_adjacent(world, world.zombies[index].position));
    let Some(position) = pos else {
        return Performed::No;
    };
    let maker = world.zombies[index].kind.id().to_owned();
    if world
        .give_birth(
            &DARKMAN_SHADOW,
            Newborn {
                kind: "mon_shadow",
                maker: Some(&maker),
                side: Side::Wild,
                position,
            },
        )
        .is_err()
    {
        return Performed::No;
    }
    if world.map.catalog().effect_rule("darkness").is_some() {
        let second = world.elapsed_moves / u64::from(crate::MOVES_PER_TURN);
        let _ = world.dose_at(
            Dose {
                id: "darkness",
                seconds: 1,
                part: None,
                intensity: 1,
            },
            second,
        );
    }
    let pick = world.combat_state().rolls.below(DARKMAN_LINES.len() as u64) as usize;
    Performed::Saying(DARKMAN_LINES[pick].clone())
}

fn prepare_breathe(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let index = world.monster_index(turn.slot)?;
    let actor = &world.zombies[index];
    let able = actor.kind.id() == "mon_breather_hub"
        || world.zombies.iter().any(|m| {
            m.kind.id() == "mon_breather_hub" && distance(m.position, actor.position) <= 3
        });
    if !able {
        return None;
    }
    world.map.catalog().monster_definition("mon_breather")?;
    let square = free_adjacent(world, actor.position)?;
    Some(Plan {
        cost: 100,
        target: None,
        square: Some(square),
    })
}

fn perform_breathe(world: &mut World<'_>, turn: &Turn<'_>, plan: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = plan
        .square
        .filter(|&p| world.map.at(p).is_some())
        .or_else(|| free_adjacent(world, world.zombies[index].position));
    let Some(position) = pos else {
        return Performed::No;
    };
    let maker = world.zombies[index].kind.id().to_owned();
    let Ok(new_slot) = world.give_birth(
        &BREATHE_SPAWN,
        Newborn {
            kind: "mon_breather",
            maker: Some(&maker),
            side: Side::Wild,
            position,
        },
    ) else {
        return Performed::No;
    };
    world.set_attack_wait(new_slot, "BREATHE", turn.now, u32::MAX);
    Performed::Yes
}
