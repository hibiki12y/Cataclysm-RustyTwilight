//! Monster `deployer`, `GRENADIER` and `GRENADIER_ELITE` special attacks
//! (C09:deploy). Spawns bots matching the thrower's side up to remaining ammo
//! and disables the attack permanently once ammo runs out.

use super::named::{declared, AttackText, Handles, NamedAttack, Performed, Plan, Turn};
use super::{Monster, World};
use crate::catalog::tactics::deployers::{deployable_monster, Deployable, DeployerSpec};
use crate::world::{
    gates,
    lifecycle::{Birth, BirthCause, Newborn, Side},
};
use crate::{Catalog, MonsterAttitude, Point};
use std::collections::BTreeMap;

const GRENADIER_RANGE: u16 = 30;
const GRENADIER_COST: u32 = 60;

/// Birth cause for bots spawned by `deployer`, `GRENADIER`, and `GRENADIER_ELITE`.
pub(in crate::world) const DEPLOY_BIRTH: BirthCause = BirthCause {
    name: "deployer",
    wave: gates::COMBAT_DEPLOYERS,
    body_only: false,
    allows: allows_birth,
    shape: |_, _| {},
};

fn allows_birth(data: &Catalog, birth: &Birth) -> bool {
    let Some(maker_id) = birth.maker.as_deref() else {
        return false;
    };
    let Some(maker) = data.monster_definition(maker_id) else {
        return false;
    };
    let Some(spawn_def) = data.monster_definition(&birth.kind) else {
        return false;
    };
    maker.starting_ammo.keys().any(|item_id| {
        crate::catalog::tactics::deployers::is_deployable_ammo(maker, item_id)
            && deployable_monster(data, item_id) == Some(spawn_def.id.as_str())
    })
}

pub(super) const DEPLOYER: NamedAttack = NamedAttack {
    handles: Handles::Actor("deployer"),
    wave: gates::COMBAT_DEPLOYERS,
    name: AttackText::new("소형 로봇 배치", "Deploy bot"),
    accepts: |_, _, attack| attack.read::<DeployerSpec>().is_ok(),
    cooldown: declared,
    switches_off: true,
    prepare: prepare_deployer,
    perform: perform_deployer,
    memory: None,
};

pub(super) const GRENADIER: NamedAttack = NamedAttack {
    handles: Handles::Id("GRENADIER"),
    wave: gates::COMBAT_DEPLOYERS,
    name: AttackText::new("투척병 배치", "Grenadier"),
    accepts: super::named::always,
    cooldown: declared,
    switches_off: true,
    prepare: prepare_grenadier,
    perform: perform_grenadier,
    memory: None,
};

pub(super) const GRENADIER_ELITE: NamedAttack = NamedAttack {
    handles: Handles::Id("GRENADIER_ELITE"),
    wave: gates::COMBAT_DEPLOYERS,
    name: AttackText::new("정예 투척병 배치", "Elite grenadier"),
    accepts: super::named::always,
    cooldown: declared,
    switches_off: true,
    prepare: prepare_grenadier,
    perform: perform_grenadier_elite,
    memory: None,
};

fn grenadier_table(elite: bool) -> BTreeMap<String, Deployable> {
    let mut map = BTreeMap::new();
    let mut add = |id: &str, message: &str, chance: i32, ammo_percentage: f32| {
        map.insert(
            id.to_owned(),
            Deployable {
                message: message.to_owned(),
                chance,
                ammo_percentage,
                range: 1,
            },
        );
    };
    if elite {
        add("bot_grenade_hack", " deploys a grenade hack!", 1, 1.0);
        add("bot_flashbang_hack", " deploys a flashbang hack!", 1, 1.0);
        add("bot_gasbomb_hack", " deploys a tear gas hack!", 1, 1.0);
        add("bot_c4_hack", " buzzes and deploys a C-4 hack!", 8, 0.75);
        add(
            "bot_mininuke_hack",
            " blares a klaxon and deploys a mininuke hack!",
            50,
            0.75,
        );
    } else {
        add(
            "bot_pacification_hack",
            " deploys a pacification hack!",
            1,
            1.0,
        );
        add("bot_flashbang_hack", " deploys a flashbang hack!", 1, 1.0);
        add("bot_gasbomb_hack", " deploys a tear gas hack!", 1, 1.0);
        add("bot_c4_hack", " buzzes and deploys a C-4 hack!", 8, 1.0);
    }
    map
}

fn prepare_deployer(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let index = world.monster_index(turn.slot)?;
    let actor = &world.zombies[index];
    if turn.foe.is_none()
        && (is_friendly(actor, world.player) || !world.sees_survivor(actor, turn.now))
    {
        return None;
    }
    Some(Plan {
        cost: 0,
        target: turn.foe,
        square: None,
    })
}

fn prepare_grenadier(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let index = world.monster_index(turn.slot)?;
    let actor = &world.zombies[index];
    if actor.attitude(world.player) == MonsterAttitude::Friend {
        return None;
    }
    let target = turn.foe?;
    let target_pos = world.target_square(target)?;
    if world.distance_to(actor.position, target_pos) > GRENADIER_RANGE {
        return None;
    }
    if empty_points_in_radius(world, actor.position, 1).is_empty() {
        return None;
    }
    Some(Plan {
        cost: GRENADIER_COST,
        target: Some(target),
        square: None,
    })
}

fn perform_deployer(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Ok(spec) = turn.attack.read::<DeployerSpec>() else {
        return Performed::No;
    };
    perform_with_table(world, turn, &spec.deployables, false)
}

fn perform_grenadier(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    perform_with_table(world, turn, &grenadier_table(false), true)
}

fn perform_grenadier_elite(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    perform_with_table(world, turn, &grenadier_table(true), true)
}

fn perform_with_table(
    world: &mut World<'_>,
    turn: &Turn<'_>,
    table: &BTreeMap<String, Deployable>,
    switch_off_when_empty: bool,
) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let actor = &world.zombies[index];
    let total_ammo: u32 = actor.original_ammo().values().copied().sum();
    if total_ammo == 0 {
        if switch_off_when_empty {
            world.switch_off_attack(turn.slot, &turn.attack.id);
        }
        return Performed::No;
    }
    let mut ammo = actor.ammunition().into_owned();
    let curr_ammo: u32 = ammo.values().copied().sum();
    if curr_ammo == 0 {
        world.switch_off_attack(turn.slot, &turn.attack.id);
        return Performed::No;
    }
    let ratio = curr_ammo as f32 / total_ammo as f32;
    let data = world.map.catalog();
    let candidates: Vec<(String, f64, &Deployable, String)> = ammo
        .iter()
        .filter(|(_, &count)| count > 0)
        .filter_map(|(item_id, _)| {
            let entry = table.get(item_id)?;
            if entry.chance <= 0 || entry.ammo_percentage < ratio {
                return None;
            }
            let mtype = deployable_monster(data, item_id)?;
            Some((
                item_id.clone(),
                1.0 / f64::from(entry.chance),
                entry,
                mtype.to_owned(),
            ))
        })
        .collect();
    if candidates.is_empty() {
        return Performed::No;
    }
    let total_weight: f64 = candidates.iter().map(|(_, w, _, _)| *w).sum();
    let mut pick_val = world.combat_state().rolls.uniform() * total_weight;
    let mut chosen = &candidates[0];
    for c in &candidates {
        if pick_val < c.1 {
            chosen = c;
            break;
        }
        pick_val -= c.1;
    }
    let (item_id, _, entry, mtype) = chosen;
    let actor = &world.zombies[index];
    let pos = actor.position;
    let maker = actor.definition.map(|d| d.id.clone()).unwrap_or_default();
    let side = if is_friendly(actor, world.player) {
        Side::Friendly
    } else {
        Side::Wild
    };
    let spots = empty_points_in_radius(world, pos, entry.range.max(1));
    if spots.is_empty() {
        return Performed::No;
    }
    let spot = if spots.len() == 1 {
        spots[0]
    } else {
        spots[world.combat_state().rolls.below(spots.len() as u64) as usize]
    };
    let message = entry.message.clone();
    let mtype = mtype.clone();
    let item_id = item_id.clone();
    if world
        .give_birth(
            &DEPLOY_BIRTH,
            Newborn {
                kind: &mtype,
                maker: (!maker.is_empty()).then_some(maker.as_str()),
                side,
                position: spot,
            },
        )
        .is_err()
    {
        return Performed::No;
    }
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::Yes;
    };
    if let Some(count) = ammo.get_mut(&item_id) {
        *count = count.saturating_sub(1);
        if *count == 0 {
            ammo.remove(&item_id);
        }
    }
    let remaining: u32 = ammo.values().copied().sum();
    world.zombies[index].set_ammunition(ammo);
    if remaining == 0 {
        world.switch_off_attack(turn.slot, &turn.attack.id);
    }
    let text = format!("{maker}{message}");
    Performed::Saying(AttackText {
        ko: text.clone().into(),
        en: text.into(),
    })
}

fn empty_points_in_radius(world: &World<'_>, center: Point, radius: u16) -> Vec<Point> {
    let mut out = Vec::new();
    for y in center.y.saturating_sub(radius)..=center.y.saturating_add(radius) {
        for x in center.x.saturating_sub(radius)..=center.x.saturating_add(radius) {
            let p = Point { x, y };
            if p == center
                || p == world.player
                || world.map.standing_cost(p).is_none()
                || world.vehicle_at(p).is_some()
                || world.npc_at(p).is_some()
                || world.zombies.iter().any(|z| z.position == p)
            {
                continue;
            }
            out.push(p);
        }
    }
    out
}

fn is_friendly(actor: &Monster<'_>, player: Point) -> bool {
    actor.attitude(player) == MonsterAttitude::Friend
}
