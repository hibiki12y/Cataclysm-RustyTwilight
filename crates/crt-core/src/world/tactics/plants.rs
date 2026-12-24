//! Plant and triffid special attacks (`C08:plants`): `GROW_VINE`, `VINE`,
//! `GROWPLANTS`, `TRIFFID_HEARTBEAT`, and `TRIFFID_GROWTH`.

use super::{
    distance,
    named::{always, declared, AttackText, Handles, NamedAttack, Performed, Plan, Turn},
    Monster, World,
};
use crate::{
    world::{
        gates,
        lifecycle::{BirthCause, Newborn, Side},
    },
    AttackReport, BodyPart, Combatant, DamageType, DamageUnit, MonsterAttitude, Point,
};

/// Birth record for vines created by `mattack::grow_vine`.
pub(in crate::world) const GROW_VINE_BIRTH: BirthCause = BirthCause {
    name: "grow_vine",
    wave: gates::COMBAT_PLANT_ATTACKS,
    body_only: false,
    allows: |_, birth| birth.kind == "mon_creeper_vine",
    shape: |_, _| {},
};

pub(super) const GROW_VINE: NamedAttack = NamedAttack {
    handles: Handles::Id("GROW_VINE"),
    wave: gates::COMBAT_PLANT_ATTACKS,
    name: AttackText::new("덩굴 성장", "grow vines"),
    accepts: always,
    cooldown: declared,
    prepare: prepare_grow_vine,
    perform: perform_grow_vine,
    switches_off: false,
    memory: None,
};

pub(super) const VINE: NamedAttack = NamedAttack {
    handles: Handles::Id("VINE"),
    wave: gates::COMBAT_PLANT_ATTACKS,
    name: AttackText::new("덩굴 채찍", "vine lash"),
    accepts: always,
    cooldown: declared,
    prepare: prepare_vine,
    perform: perform_vine,
    switches_off: false,
    memory: None,
};

pub(super) const GROWPLANTS: NamedAttack = NamedAttack {
    handles: Handles::Id("GROWPLANTS"),
    wave: gates::COMBAT_PLANT_ATTACKS,
    name: AttackText::new("식물 번식", "grow plants"),
    accepts: always,
    cooldown: declared,
    prepare: prepare_growplants,
    perform: perform_growplants,
    switches_off: false,
    memory: None,
};

pub(super) const TRIFFID_HEARTBEAT: NamedAttack = NamedAttack {
    handles: Handles::Id("TRIFFID_HEARTBEAT"),
    wave: gates::COMBAT_PLANT_ATTACKS,
    name: AttackText::new("트리피드 맥동", "triffid heartbeat"),
    accepts: always,
    cooldown: declared,
    prepare: prepare_triffid_heartbeat,
    perform: perform_triffid_heartbeat,
    switches_off: false,
    memory: None,
};

pub(super) const TRIFFID_GROWTH: NamedAttack = NamedAttack {
    handles: Handles::Id("TRIFFID_GROWTH"),
    wave: gates::COMBAT_PLANT_ATTACKS,
    name: AttackText::new("트리피드 성장", "triffid growth"),
    accepts: always,
    cooldown: declared,
    prepare: prepare_triffid_growth,
    perform: perform_triffid_growth,
    switches_off: false,
    memory: None,
};

fn tile_open_for_vine(world: &World<'_>, p: Point) -> bool {
    world.map.standing_cost(p).is_some()
        && p != world.player
        && world.vehicle_at(p).is_none()
        && world.npc_at(p).is_none()
        && !world.zombies.iter().any(|m| m.position == p)
}

fn adjacent_tiles(world: &World<'_>, center: Point, radius: u16) -> Vec<Point> {
    let mut out = Vec::new();
    let r = i32::from(radius);
    let w = i32::from(world.map.width());
    let h = i32::from(world.map.height());
    for dy in -r..=r {
        for dx in -r..=r {
            let x = i32::from(center.x) + dx;
            let y = i32::from(center.y) + dy;
            if x >= 0 && y >= 0 && x < w && y < h {
                out.push(Point {
                    x: x as u16,
                    y: y as u16,
                });
            }
        }
    }
    out
}

fn side_of(actor: &Monster<'_>, player: Point) -> Side {
    if actor.attitude(player) == MonsterAttitude::Friend {
        Side::Friendly
    } else {
        Side::Wild
    }
}

fn set_terrain(world: &mut World<'_>, p: Point, ter_id: &str) {
    let Some(mut cell) = world.map.at(p) else {
        return;
    };
    let Some(ter) = world.map.catalog().terrain(ter_id) else {
        return;
    };
    cell.terrain = ter;
    world.edit_site(p, cell);
}

fn plant_hit_player(world: &mut World<'_>, attacker_id: &str, kind: DamageType, amount: u16) {
    let report = AttackReport::new(
        Combatant::Monster(attacker_id.to_owned()),
        Combatant::Player,
        10,
        0,
    );
    let unit = DamageUnit {
        kind,
        amount,
        penetration: 0,
    };
    world.resolve_incoming(
        report,
        BodyPart::Torso,
        vec![unit],
        false,
        None,
        crate::world::martial::Guard::default(),
    );
}

fn prepare_grow_vine(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let index = world.monster_index(turn.slot)?;
    let actor = &world.zombies[index];
    if actor.attitude(world.player) == MonsterAttitude::Friend
        && distance(world.player, actor.position) <= 3
    {
        return None;
    }
    let has_open = adjacent_tiles(world, actor.position, 1)
        .into_iter()
        .any(|p| p != actor.position && tile_open_for_vine(world, p));
    has_open.then_some(Plan {
        cost: 100,
        target: None,
        square: Some(actor.position),
    })
}

fn perform_grow_vine(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let origin = world.zombies[index].position;
    let side = side_of(&world.zombies[index], world.player);
    let maker = world.zombies[index].kind.id().to_owned();
    let count = 1 + world.combat_state().rolls.below(8) as usize;
    let mut spawned = 0usize;
    for _ in 0..count {
        let open: Vec<Point> = adjacent_tiles(world, origin, 1)
            .into_iter()
            .filter(|&p| p != origin && tile_open_for_vine(world, p))
            .collect();
        if open.is_empty() {
            break;
        }
        let pick = open[world.combat_state().rolls.below(open.len() as u64) as usize];
        let young = Newborn {
            kind: "mon_creeper_vine",
            maker: Some(&maker),
            side,
            position: pick,
        };
        if world.give_birth(&GROW_VINE_BIRTH, young).is_ok() {
            spawned += 1;
        }
    }
    if spawned > 0 {
        Performed::Yes
    } else {
        Performed::No
    }
}

fn prepare_vine(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let index = world.monster_index(turn.slot)?;
    let actor = &world.zombies[index];
    if actor.attitude(world.player) == MonsterAttitude::Friend {
        return None;
    }
    (distance(actor.position, world.player) <= 1).then_some(Plan {
        cost: 100,
        target: None,
        square: Some(world.player),
    })
}

fn perform_vine(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let actor_pos = world.zombies[index].position;
    let attacker_id = world.zombies[index].kind.id().to_owned();
    if distance(actor_pos, world.player) > 1 {
        return Performed::No;
    }
    let dmg = 4 + world.combat_state().rolls.below(5) as u16;
    plant_hit_player(world, &attacker_id, DamageType::Bash, dmg);
    Performed::Yes
}

fn prepare_growplants(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let index = world.monster_index(turn.slot)?;
    Some(Plan {
        cost: 100,
        target: None,
        square: Some(world.zombies[index].position),
    })
}

fn perform_growplants(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let center = world.zombies[index].position;
    let attacker_id = world.zombies[index].kind.id().to_owned();
    let friendly = world.zombies[index].attitude(world.player) == MonsterAttitude::Friend;
    for p in adjacent_tiles(world, center, 3) {
        let Some(cell) = world.map.at(p) else {
            continue;
        };
        let ter_id = cell.terrain.id.as_str();
        let diggable = cell.terrain.flags.contains("DIGGABLE")
            || cell.terrain.flags.contains("TREE")
            || ter_id == "t_tree_young";
        if !diggable {
            continue;
        }
        let bashable = cell.terrain.flags.contains("BASHABLE");
        if bashable && world.combat_state().rolls.below(3) == 0 {
            set_terrain(world, p, "t_dirtmound");
            continue;
        }
        if world.combat_state().rolls.below(4) != 0 {
            if world.combat_state().rolls.below(3) == 0 {
                set_terrain(world, p, "t_underbrush");
            }
            continue;
        }
        if friendly && p == world.player {
            continue;
        }
        set_terrain(world, p, "t_tree_young");
        if p == world.player {
            let dmg = 10 + world.combat_state().rolls.below(21) as u16;
            plant_hit_player(world, &attacker_id, DamageType::Stab, dmg);
        }
    }
    if world.combat_state().rolls.below(5) == 0 {
        for p in adjacent_tiles(world, center, 5) {
            let Some(cell) = world.map.at(p) else {
                continue;
            };
            let ter_id = cell.terrain.id.as_str();
            if ter_id != "t_tree_young" && ter_id != "t_underbrush" {
                continue;
            }
            if friendly && p == world.player {
                continue;
            }
            if ter_id == "t_tree_young" {
                set_terrain(world, p, "t_tree");
            } else {
                set_terrain(world, p, "t_tree_young");
                if p == world.player {
                    let dmg = 10 + world.combat_state().rolls.below(21) as u16;
                    plant_hit_player(world, &attacker_id, DamageType::Stab, dmg);
                }
            }
        }
    }
    Performed::Yes
}

fn prepare_triffid_heartbeat(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let index = world.monster_index(turn.slot)?;
    Some(Plan {
        cost: 300,
        target: None,
        square: Some(world.zombies[index].position),
    })
}

fn perform_triffid_heartbeat(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let origin = world.zombies[index].position;
    let friendly = world.zombies[index].attitude(world.player) == MonsterAttitude::Friend;
    world.noise(origin, 70, turn.now);
    if !friendly && distance(origin, world.player) > 5 {
        for p in adjacent_tiles(world, origin, 3) {
            let is_root_wall = world
                .map
                .at(p)
                .is_some_and(|c| c.terrain.id == "t_root_wall");
            if tile_open_for_vine(world, p) && world.combat_state().rolls.below(4) == 0 {
                set_terrain(world, p, "t_root_wall");
            } else if is_root_wall && world.combat_state().rolls.below(10) == 0 {
                set_terrain(world, p, "t_dirt");
            }
        }
    }
    Performed::Saying(AttackText::new("쿵-쿵.", "thu-THUMP."))
}

fn prepare_triffid_growth(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let _ = world.monster_index(turn.slot)?;
    world
        .map
        .catalog()
        .monster_definition("mon_triffid")
        .is_some()
        .then_some(Plan {
            cost: 100,
            target: None,
            square: None,
        })
}

fn perform_triffid_growth(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let Some(def) = world.map.catalog().monster_definition("mon_triffid") else {
        return Performed::No;
    };
    let data = world.map.catalog();
    let wave = world.wave;
    let actor = &mut world.zombies[index];
    actor.transform(def);
    actor.restart_named_attacks(data, turn.now, wave);
    Performed::Yes
}
