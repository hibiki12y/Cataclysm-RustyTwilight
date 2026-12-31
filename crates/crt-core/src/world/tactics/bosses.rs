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
    AttackText::new("\"제발 그만둬\"", "\"Stop it please\""),
    AttackText::new(
        "\"우리가 너를 도울 수 있게 해주겠니\"",
        "\"Let us help you\"",
    ),
    AttackText::new(
        "\"우리는 너를 해치려는게 아니야\"",
        "\"We wish you no harm\"",
    ),
    AttackText::new("\"겁 먹지마\"", "\"Do not fear\""),
    AttackText::new("\"우리가 널 도와줄 수 있어\"", "\"We can help you\""),
    AttackText::new("\"우리는 네 친구가 되러 왔단다\"", "\"We are friendly\""),
    AttackText::new("\"제발 그러지마\"", "\"Please dont\""),
];

fn can_place_spawn(world: &World<'_>, def: Option<&crate::MonsterDefinition>, p: Point) -> bool {
    world.can_monster_stand(def, p)
        && p != world.player
        && !world.zombies.iter().any(|m| m.position == p)
        && world.npc_at(p).is_none()
}

fn free_adjacent(
    world: &World<'_>,
    center: Point,
    def: Option<&crate::MonsterDefinition>,
) -> Option<Point> {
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
            if can_place_spawn(world, def, p) {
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
    let def = world.map.catalog().monster_definition("mon_shadow")?;
    let square = free_adjacent(world, actor.position, Some(def))?;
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
    let def = world.map.catalog().monster_definition("mon_shadow");
    let pos = plan
        .square
        .filter(|&p| can_place_spawn(world, def, p))
        .or_else(|| free_adjacent(world, world.zombies[index].position, def));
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
    let def = world.map.catalog().monster_definition("mon_breather")?;
    let square = free_adjacent(world, actor.position, Some(def))?;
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
    let def = world.map.catalog().monster_definition("mon_breather");
    let pos = plan
        .square
        .filter(|&p| can_place_spawn(world, def, p))
        .or_else(|| free_adjacent(world, world.zombies[index].position, def));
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

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::OnceLock};

    use serde_json::json;

    use super::*;
    use crate::{Catalog, MapSpec, Survivor, Wave, ZombieKind};

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    /// What: `JACKSON` transforming a valley zombie (`definition == None`)
    /// saves and restores cleanly. Why: audit P0-4 — `snapshot/actors.rs:212`
    /// required `source.definition.is_some()`. How: spawn a valley
    /// `ZombieKind::Basic` zombie beside Jackson, run `perform_jackson`, and
    /// restore the snapshot onto a fresh copy.
    #[test]
    fn jackson_transforms_valley_zombie_and_restores_snapshot() {
        let make = || {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": [".....", ".....", "....."],
                "fill_ter": "t_floor"
            }))
            .unwrap();
            let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 1 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(data())).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_monster_tactics().unwrap();
            w.enable_advanced_tactics().unwrap();
            w.spawn_zombie(
                Point { x: 3, y: 1 },
                crate::ZombieStats {
                    hp: 80,
                    speed: 70,
                    vision_night: 4,
                    melee_dice: 1,
                    melee_dice_sides: 4,
                    attack_cost: 100,
                },
            )
            .unwrap();
            w.spawn_monster(Point { x: 2, y: 1 }, "mon_zombie_jackson")
                .unwrap();
            w
        };
        let mut w = make();
        assert_eq!(w.zombies[0].kind, ZombieKind::Basic);
        assert!(w.zombies[0].definition.is_none());
        let jackson_idx = w
            .zombies
            .iter()
            .position(|m| m.kind.id() == "mon_zombie_jackson")
            .unwrap();
        let decl = w.zombies[jackson_idx].definition.unwrap().tactics.declared["JACKSON"].clone();
        let turn = Turn {
            slot: w.zombies[jackson_idx].spawn_index,
            now: 0,
            foe: None,
            attack: &decl,
        };
        let plan = prepare_jackson(&w, &turn).unwrap();
        perform_jackson(&mut w, &turn, &plan);
        assert_eq!(w.zombies[0].kind.id(), "mon_zombie_dancer");
        let snap = w.snapshot().unwrap();
        let mut resumed = make();
        resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(resumed.zombies[0].kind.id(), "mon_zombie_dancer");
    }

    /// What: `free_adjacent` skips deep water tiles for non-swimming spawns.
    /// Why: audit P0-13 — spawned `mon_breather` cannot stand in `DEEP_WATER`,
    /// and neither `mon_shadow` nor `mon_breather` can stand on vehicles. How:
    /// surround center with `t_water_dp` and confirm `free_adjacent` returns
    /// `None` for `mon_breather`.
    #[test]
    fn free_adjacent_skips_deep_water() {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["www", "w.w", "www"],
            "fill_ter": "t_floor",
            "terrain": {".": "t_floor", "w": "t_water_dp"},
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        assert_eq!(
            free_adjacent(
                &w,
                Point { x: 1, y: 1 },
                data().monster_definition("mon_breather"),
            ),
            None
        );
    }
}
