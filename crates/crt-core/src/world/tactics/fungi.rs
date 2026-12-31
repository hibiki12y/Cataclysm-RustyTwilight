//! Fungal monster special attacks (`C08:fungi`) and death spores (`C03:fungus`).
//!
//! Covers all 8 BN `FUNGUS*` attacks plus `FUNGAL_TRAIL` and `PLANT`, strictly
//! gated on `gates::COMBAT_FUNGAL_ATTACKS`. Spores, walls and young fungaloids
//! spawn through `lifecycle::births` so every birth is recorded deterministically
//! and survives snapshot save/restore.
use super::{
    distance,
    named::{declared, AttackText, Handles, NamedAttack, Performed, Plan, Turn},
    World,
};
use crate::{
    catalog::AttackDeclaration,
    random::Random,
    world::{
        combat::{AttackReport, Combatant, Target},
        death::KillCredit,
        gates,
        lifecycle::{BirthCause, Newborn, Side},
        ranged::BlastQueue,
    },
    BodyPart, Catalog, DamageType, DamageUnit, FieldKind, Monster, MonsterDefinition, Point,
};

const SPORE_ID: &str = "mon_spore";
const FUNGAL_WALL_ID: &str = "mon_fungal_wall";
const YOUNG_ID: &str = "mon_fungaloid_young";
const ADULT_ID: &str = "mon_fungaloid";
const HEDGEROW_ID: &str = "mon_fungal_hedgerow";
const TENDRIL_ID: &str = "mon_fungal_tendril";

/// Birth record for spores released by fungal attacks or deaths.
pub(in crate::world) static FUNGAL_SPORE: BirthCause = BirthCause {
    name: "fungal_spore",
    wave: gates::COMBAT_FUNGAL_ATTACKS,
    body_only: false,
    allows: |_, birth| birth.kind == SPORE_ID && birth.side == Side::Wild,
    shape: |_, _| {},
};

/// Birth record for fungal walls sprouted by `FUNGUS_SPROUT` or `FUNGUS_FORTIFY`.
pub(in crate::world) static FUNGAL_WALL: BirthCause = BirthCause {
    name: "fungal_wall",
    wave: gates::COMBAT_FUNGAL_ATTACKS,
    body_only: false,
    allows: |_, birth| birth.kind == FUNGAL_WALL_ID && birth.side == Side::Wild,
    shape: |_, _| {},
};

/// Birth record for a spore maturing into a young fungaloid (`PLANT`).
pub(in crate::world) static FUNGAL_YOUNG: BirthCause = BirthCause {
    name: "fungal_young",
    wave: gates::COMBAT_FUNGAL_ATTACKS,
    body_only: false,
    allows: |_, birth| birth.kind == YOUNG_ID && birth.side == Side::Wild,
    shape: |_, _| {},
};

/// Birth record for hedgerows raised by `FUNGUS_FORTIFY`.
pub(in crate::world) static FUNGAL_HEDGEROW: BirthCause = BirthCause {
    name: "fungal_hedgerow",
    wave: gates::COMBAT_FUNGAL_ATTACKS,
    body_only: false,
    allows: |_, birth| birth.kind == HEDGEROW_ID && birth.side == Side::Wild,
    shape: |_, _| {},
};

/// Birth record for tendrils raised by `FUNGUS_FORTIFY` when already fortified.
pub(in crate::world) static FUNGAL_TENDRIL: BirthCause = BirthCause {
    name: "fungal_tendril",
    wave: gates::COMBAT_FUNGAL_ATTACKS,
    body_only: false,
    allows: |_, birth| birth.kind == TENDRIL_ID && birth.side == Side::Wild,
    shape: |_, _| {},
};

fn always(_: &Catalog, _: &MonsterDefinition, _: &AttackDeclaration) -> bool {
    true
}

fn any_turn(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let idx = world.monster_index(turn.slot)?;
    let pos = world.zombies[idx].position;
    Some(Plan {
        cost: 0,
        target: None,
        square: Some(pos),
    })
}

fn adjacent_foe(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let idx = world.monster_index(turn.slot)?;
    let pos = world.zombies[idx].position;
    let foe = turn.foe?;
    let target_pos = match foe {
        Target::Player => world.player,
        Target::Monster(slot) => world.zombies[world.monster_index(slot)?].position,
        Target::Resident(id) => world.npc(id)?.position,
        Target::Vehicle { .. } => return None,
    };
    (distance(pos, target_pos) <= 1).then_some(Plan {
        cost: 150,
        target: Some(foe),
        square: Some(target_pos),
    })
}

fn points_in_radius(world: &World<'_>, center: Point, radius: i32) -> Vec<Point> {
    let mut out = Vec::new();
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let Some(x) = u16::try_from(i32::from(center.x) + dx).ok() else {
                continue;
            };
            let Some(y) = u16::try_from(i32::from(center.y) + dy).ok() else {
                continue;
            };
            let p = Point { x, y };
            if world.map.at(p).is_some() {
                out.push(p);
            }
        }
    }
    out
}

fn has_mycus_truce(world: &World<'_>) -> bool {
    world.has_mutation("THRESH_MYCUS") || world.has_mutation("THRESH_MARLOSS")
}

#[derive(Clone, Copy, Debug)]
struct DangerousFungiOptions {
    young_allowed: bool,
    young_base_rate: u64,
    young_bubble_divider: u64,
    spore_chance: f64,
    advanced_creatures_threshold: u64,
    spore_creatures_threshold: u64,
}

fn live_creatures(world: &World<'_>) -> u64 {
    world.zombies.iter().filter(|m| m.hp > 0).count() as u64
}

fn dangerous_fungi_options(world: &World<'_>) -> Option<DangerousFungiOptions> {
    if !world.in_wave(gates::FUNGUS_ADVANCED_OPTIONS) || !world.option_effects_enabled() {
        return None;
    }
    let opts = world.map.catalog().options();
    let young_allowed = opts.bool("MON_FUNGALOID_YOUNG_ALLOWED");
    let young_base_rate = opts.int("MON_FUNGALOID_YOUNG_SPAWN_BASE_RATE");
    let young_bubble_divider = opts.int("MON_FUNGALOID_YOUNG_SPAWN_BUBBLE_CREATURES_DIVIDER");
    let spore_chance = opts.number("FUNGUS_SPORE_CHANCE");
    let advanced_threshold = opts.int("FUNGUS_ADVANCED_CREATURES_THRESHOLD");
    let spore_threshold = opts.int("FUNGUS_SPORE_CREATURES_THRESHOLD");
    if young_allowed.is_none()
        && young_base_rate.is_none()
        && young_bubble_divider.is_none()
        && spore_chance.is_none()
        && advanced_threshold.is_none()
        && spore_threshold.is_none()
    {
        return None;
    }
    Some(DangerousFungiOptions {
        young_allowed: young_allowed.unwrap_or(false),
        young_base_rate: young_base_rate.unwrap_or(10).max(1) as u64,
        young_bubble_divider: young_bubble_divider.unwrap_or(5).max(1) as u64,
        spore_chance: spore_chance.unwrap_or(0.25).clamp(0.0, 1.0),
        advanced_creatures_threshold: advanced_threshold.unwrap_or(25).max(1) as u64,
        spore_creatures_threshold: spore_threshold.unwrap_or(250).max(0) as u64,
    })
}

/// BN `fungal_effects::fungalize`: tries to spawn a spore on an empty passable
/// square or fungalize terrain. Respects fungal immunity/resistance rules.
pub(in crate::world) fn fungalize_spot(
    world: &mut World<'_>,
    pos: Point,
    spore_chance_pct: u64,
    rolls: &mut Random,
) -> bool {
    if !world.in_wave(gates::COMBAT_FUNGAL_ATTACKS) || world.map.at(pos).is_none() {
        return false;
    }
    let effective_chance = match dangerous_fungi_options(world) {
        Some(opts) if live_creatures(world) > opts.spore_creatures_threshold => 0,
        _ => spore_chance_pct,
    };
    let occupied = pos == world.player
        || world.zombies.iter().any(|m| m.hp > 0 && m.position == pos)
        || world.npc_at(pos).is_some();
    let passable = world.can_monster_stand(world.map.catalog().monster_definition(SPORE_ID), pos);

    if pos == world.player {
        if !has_mycus_truce(world) && !world.has_mutation("M_IMMUNE") && rolls.below(10) == 0 {
            return world.infect_player_fungus(600);
        }
        return false;
    }
    if !occupied
        && passable
        && effective_chance > 0
        && rolls.below(100) < effective_chance
        && world.lifecycle_enabled()
    {
        let _ = world.give_birth(
            &FUNGAL_SPORE,
            Newborn {
                kind: SPORE_ID,
                maker: None,
                side: Side::Wild,
                position: pos,
            },
        );
        return true;
    }
    world.spread_fungus(pos, rolls)
}

fn perform_fungus(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Some(idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[idx].position;
    world.noise(pos, 60, world.elapsed_moves);
    let on_fungus = world.is_fungal_terrain(pos);
    let mut rolls = world.combat_state().rolls;
    let radius = if rolls.below(4) == 0 { 2 } else { 1 };
    let chance = if on_fungus { 50 } else { 20 } / ((radius as u64 + 1) * (radius as u64 + 1));
    let points = points_in_radius(world, pos, radius);
    for p in points {
        if p == pos {
            continue;
        }
        let d = distance(pos, p).max(1) as u64;
        if rolls.below(d) == 0 && world.map.standing_cost(p).is_some() {
            fungalize_spot(world, p, chance, &mut rolls);
        }
    }
    world.combat_state().rolls = rolls;
    Performed::Yes
}

fn perform_fungus_advanced(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    if !world.in_wave(gates::FUNGUS_ADVANCED_OPTIONS) {
        return Performed::No;
    }
    let Some(idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[idx].position;
    world.noise(pos, 60, world.elapsed_moves);
    let opts = dangerous_fungi_options(world);
    let base_pct = opts.map_or(20.0, |o| o.spore_chance * 100.0);
    let adv_cap = opts.map_or(20, |o| o.advanced_creatures_threshold);
    let creatures = live_creatures(world);
    let scaled = if creatures > adv_cap {
        base_pct * (adv_cap as f64 / creatures as f64)
    } else {
        base_pct
    };
    let chance = scaled.round().clamp(0.0, 100.0) as u64;
    let mut rolls = world.combat_state().rolls;
    let radius = if rolls.below(2) == 0 { 1 } else { 2 };
    for p in points_in_radius(world, pos, radius) {
        if p == pos {
            continue;
        }
        if world.map.standing_cost(p).is_some() {
            fungalize_spot(world, p, chance, &mut rolls);
        }
    }
    world.combat_state().rolls = rolls;
    Performed::Yes
}

fn perform_fungus_haze(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Some(idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[idx].position;
    world.noise(pos, 60, world.elapsed_moves);
    if world.environment.is_some() {
        let mut rolls = world.combat_state().rolls;
        let cells = points_in_radius(world, pos, 3)
            .into_iter()
            .map(|p| (p, 1 + rolls.below(2) as u8))
            .collect();
        world.combat_state().rolls = rolls;
        let _ = world.add_field_area(FieldKind::FungalHaze, cells);
    }
    Performed::Yes
}

fn perform_fungus_big_blossom(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Some(idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[idx].position;
    let mut firealarm = false;
    let area = points_in_radius(world, pos, 6);
    if world.environment.is_some() {
        let mut haze = Vec::new();
        for &p in &area {
            if world.field_at(p, FieldKind::Fire) > 0 {
                firealarm = true;
            }
            if firealarm {
                world.clear_field(p, FieldKind::Fire);
                world.clear_field(p, FieldKind::Smoke);
                haze.push((p, 3));
            }
        }
        let _ = world.add_field_area(FieldKind::FungalHaze, haze);
    }
    if !firealarm {
        let mut rolls = world.combat_state().rolls;
        for p in points_in_radius(world, pos, 2) {
            if p != pos {
                fungalize_spot(world, p, 10, &mut rolls);
            }
        }
        world.combat_state().rolls = rolls;
    }
    Performed::Yes
}

fn random_body_part(rolls: &mut Random) -> BodyPart {
    BodyPart::MAIN[rolls.below(BodyPart::MAIN.len() as u64) as usize]
}

fn hurt_player_cut(world: &mut World<'_>, part: BodyPart, amount: u16) -> u32 {
    let units = vec![DamageUnit {
        kind: DamageType::Cut,
        amount,
        penetration: 0,
    }];
    let guard = world.incoming_guard(
        world.elapsed_moves,
        part,
        &units,
        &world.current_bonuses(),
        true,
    );
    let report = AttackReport::new(Combatant::Player, Combatant::Player, 0, 0);
    world.resolve_incoming(report, part, units, false, Some(100), guard)
}

fn perform_fungus_inject(world: &mut World<'_>, _turn: &Turn<'_>, plan: &Plan) -> Performed {
    if has_mycus_truce(world) {
        return Performed::Yes;
    }
    let Some(Target::Player) = plan.target else {
        return Performed::No;
    };
    let mut rolls = world.combat_state().rolls;
    let part = random_body_part(&mut rolls);
    let rolled = 5 + rolls.below(7) as u16;
    world.combat_state().rolls = rolls;
    let dam = hurt_player_cut(world, part, rolled);
    let mut rolls = world.combat_state().rolls;
    if dam > 0 && !world.has_mutation("M_IMMUNE") {
        let denom = (10_i32 - dam as i32).max(1) as u64;
        if rolls.below(denom) == 0 {
            world.infect_player_fungus(600);
        }
    }
    world.combat_state().rolls = rolls;
    Performed::Yes
}

fn perform_fungus_bristle(world: &mut World<'_>, turn: &Turn<'_>, plan: &Plan) -> Performed {
    if has_mycus_truce(world) {
        return Performed::No;
    }
    let Some(target) = plan.target else {
        return Performed::No;
    };
    let mut rolls = world.combat_state().rolls;
    let rolled = 7 + rolls.below(10) as u16;
    let part = random_body_part(&mut rolls);
    world.combat_state().rolls = rolls;
    match target {
        Target::Player => {
            let dam = hurt_player_cut(world, part, rolled);
            let mut rolls = world.combat_state().rolls;
            if dam > 0 && !world.has_mutation("M_IMMUNE") {
                let denom = (15_i32 - dam as i32).max(1) as u64;
                if rolls.below(denom) == 0 {
                    world.infect_player_fungus(1200);
                }
            }
            world.combat_state().rolls = rolls;
        }
        Target::Monster(slot) => {
            if let Some(idx) = world.monster_index(slot) {
                let mut blasts = BlastQueue::default();
                world.strike_as(idx, u32::from(rolled), KillCredit::Other, &mut blasts);
                blasts.resolve(world);
            }
        }
        Target::Resident(id) => {
            world.hurt_npc(id, rolled);
        }
        Target::Vehicle { .. } => {}
    }
    let _ = turn;
    Performed::Yes
}

fn perform_fungus_growth(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Some(idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let wave = world.wave();
    let data = world.map.catalog();
    let Some(def) = data.monster_definition(ADULT_ID) else {
        return Performed::No;
    };
    world.zombies[idx].transform(def);
    world.zombies[idx].timers.grown_form = Some(ADULT_ID.to_owned());
    world.zombies[idx].restart_named_attacks(data, turn.now, wave);
    Performed::Yes
}

fn perform_fungus_sprout(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Some(idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[idx].position;
    if !world.lifecycle_enabled() {
        return Performed::No;
    }
    let mut spawned = false;
    let occ = crate::world::occupancy::WindowGrid::<9>::build(
        world,
        pos,
        1,
        crate::world::occupancy::WindowOptions {
            living_only: true,
            crowd_exclude: None,
        },
    );
    for p in points_in_radius(world, pos, 1) {
        let occ_hit = occ.occupied(p);
        #[cfg(test)]
        debug_assert_eq!(
            occ_hit,
            world.zombies.iter().any(|m| m.hp > 0 && m.position == p) || world.npc_at(p).is_some()
        );
        let occupied = p == world.player || occ_hit;
        if !occupied
            && world.can_monster_stand(world.map.catalog().monster_definition(FUNGAL_WALL_ID), p)
            && world
                .give_birth(
                    &FUNGAL_WALL,
                    Newborn {
                        kind: FUNGAL_WALL_ID,
                        maker: None,
                        side: Side::Wild,
                        position: p,
                    },
                )
                .is_ok()
        {
            spawned = true;
        }
    }
    if spawned {
        Performed::Yes
    } else {
        Performed::No
    }
}

fn perform_fungus_fortify(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Some(idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[idx].position;
    if has_mycus_truce(world) {
        return Performed::No;
    }
    let mut fortified = false;
    if world.lifecycle_enabled() {
        let occ = crate::world::occupancy::WindowGrid::<9>::build(
            world,
            pos,
            1,
            crate::world::occupancy::WindowOptions {
                living_only: true,
                crowd_exclude: None,
            },
        );
        for p in points_in_radius(world, pos, 1) {
            if p == pos {
                continue;
            }
            let occ_hit = occ.occupied(p);
            #[cfg(test)]
            debug_assert_eq!(
                occ_hit,
                world.zombies.iter().any(|m| m.hp > 0 && m.position == p)
                    || world.npc_at(p).is_some()
            );
            let occupied = p == world.player || occ_hit;
            if !occupied
                && world.can_monster_stand(world.map.catalog().monster_definition(HEDGEROW_ID), p)
                && world
                    .give_birth(
                        &FUNGAL_HEDGEROW,
                        Newborn {
                            kind: HEDGEROW_ID,
                            maker: None,
                            side: Side::Wild,
                            position: p,
                        },
                    )
                    .is_ok()
            {
                fortified = true;
            }
        }
    }
    if fortified {
        return Performed::Yes;
    }
    let dist = distance(pos, world.player);
    if dist <= 3 || dist >= 12 {
        return Performed::No;
    }
    let mut rolls = world.combat_state().rolls;
    let dx = rolls.below(3) as i32 - 1;
    let dy = rolls.below(3) as i32 - 1;
    let part = random_body_part(&mut rolls);
    let rolled = 5 + rolls.below(7) as u16;
    world.combat_state().rolls = rolls;
    let (Ok(hx), Ok(hy)) = (
        u16::try_from(i32::from(world.player.x) + dx),
        u16::try_from(i32::from(world.player.y) + dy),
    ) else {
        return Performed::No;
    };
    let hit_pos = Point { x: hx, y: hy };
    if hit_pos == world.player {
        hurt_player_cut(world, part, rolled);
        return Performed::Yes;
    }
    let occupied = world
        .zombies
        .iter()
        .any(|m| m.hp > 0 && m.position == hit_pos)
        || world.npc_at(hit_pos).is_some();
    if !occupied
        && world.can_monster_stand(world.map.catalog().monster_definition(TENDRIL_ID), hit_pos)
        && world.lifecycle_enabled()
        && world
            .give_birth(
                &FUNGAL_TENDRIL,
                Newborn {
                    kind: TENDRIL_ID,
                    maker: None,
                    side: Side::Wild,
                    position: hit_pos,
                },
            )
            .is_ok()
    {
        return Performed::Yes;
    }
    Performed::No
}

fn perform_fungal_trail(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Some(idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[idx].position;
    let mut rolls = world.combat_state().rolls;
    let _ = world.spread_fungus(pos, &mut rolls);
    world.combat_state().rolls = rolls;
    Performed::No
}

fn perform_plant(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Some(idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[idx].position;
    let mut rolls = world.combat_state().rolls;
    let opts = dangerous_fungi_options(world);
    let (allow_young, young_denom) = match opts {
        Some(o) => {
            let denom = o
                .young_base_rate
                .saturating_add(live_creatures(world) / o.young_bubble_divider)
                .max(1);
            (o.young_allowed, denom)
        }
        None => (true, 100),
    };
    if allow_young && world.is_fungal_terrain(pos) && rolls.below(young_denom) == 0 {
        let wave = world.wave();
        let data = world.map.catalog();
        if let Some(young_def) = data.monster_definition(YOUNG_ID) {
            world.combat_state().rolls = rolls;
            world.zombies[idx].transform(young_def);
            world.zombies[idx].timers.grown_form = Some(YOUNG_ID.to_owned());
            world.zombies[idx].restart_named_attacks(data, turn.now, wave);
            return Performed::Yes;
        }
    }
    let _ = world.spread_fungus(pos, &mut rolls);
    for p in points_in_radius(world, pos, 1) {
        if p != pos && rolls.below(3) != 0 {
            fungalize_spot(world, p, 10, &mut rolls);
        }
    }
    world.combat_state().rolls = rolls;
    if let Some(idx) = world.monster_index(turn.slot) {
        let hp = world.zombies[idx].hp;
        let mut blasts = BlastQueue::default();
        // `mon_spore` has death_function ["DISINTEGRATE"], so fungal_death does not fire.
        world.strike_as(idx, u32::from(hp), KillCredit::Other, &mut blasts);
        blasts.resolve(world);
    }
    Performed::Yes
}

/// BN `mdeath::fungus`: called once per dying fungal monster from
/// `death/clouds.rs::release_death_fields`. Emits `Pouf!` noise and
/// fungalizes/spores adjacent passable tiles using a dedicated event stream.
pub(in crate::world) fn fungal_death(world: &mut World<'_>, actor: &Monster<'_>) {
    if !world.in_wave(gates::COMBAT_FUNGAL_ATTACKS) {
        return;
    }
    let Some(def) = actor.definition else {
        return;
    };
    if !def.life.death_functions.contains("FUNGUS") {
        return;
    }
    let pos = actor.position;
    world.noise(pos, 60, world.elapsed_moves);
    let mut rolls = if world.environment.is_some() {
        world.field_rolls(
            world.elapsed_moves,
            FieldKind::FungalHaze,
            actor.spawn_index as u64 ^ 0x6675_6e67_7573_0000,
        )
    } else {
        Random(world.elapsed_moves ^ (actor.spawn_index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
    };
    for p in points_in_radius(world, pos, 1) {
        if world.map.standing_cost(p).is_some() {
            fungalize_spot(world, p, 10, &mut rolls);
        }
    }
}

macro_rules! fungal_attack {
    ($const_name:ident, $id:literal, $ko:literal, $en:literal, $prepare:expr, $perform:expr) => {
        pub(in crate::world) static $const_name: NamedAttack = NamedAttack {
            handles: Handles::Id($id),
            wave: gates::COMBAT_FUNGAL_ATTACKS,
            name: AttackText::new($ko, $en),
            accepts: always,
            cooldown: declared,
            prepare: $prepare,
            perform: $perform,
            switches_off: false,
            memory: None,
        };
    };
}

fungal_attack!(
    FUNGUS,
    "FUNGUS",
    "포자 방출",
    "Spores",
    any_turn,
    perform_fungus
);
fungal_attack!(
    FUNGUS_HAZE,
    "FUNGUS_HAZE",
    "균류 안개",
    "Fungal haze",
    any_turn,
    perform_fungus_haze
);
fungal_attack!(
    FUNGUS_BIG_BLOSSOM,
    "FUNGUS_BIG_BLOSSOM",
    "대포자",
    "Big blossom",
    any_turn,
    perform_fungus_big_blossom
);
fungal_attack!(
    FUNGUS_INJECT,
    "FUNGUS_INJECT",
    "균류 주입",
    "Fungal injection",
    adjacent_foe,
    perform_fungus_inject
);
fungal_attack!(
    FUNGUS_BRISTLE,
    "FUNGUS_BRISTLE",
    "가시 촉수",
    "Bristle swipe",
    adjacent_foe,
    perform_fungus_bristle
);
fungal_attack!(
    FUNGUS_GROWTH,
    "FUNGUS_GROWTH",
    "성장",
    "Fungal growth",
    any_turn,
    perform_fungus_growth
);
fungal_attack!(
    FUNGUS_SPROUT,
    "FUNGUS_SPROUT",
    "균류 벽 생성",
    "Fungal sprout",
    any_turn,
    perform_fungus_sprout
);
fungal_attack!(
    FUNGUS_FORTIFY,
    "FUNGUS_FORTIFY",
    "균류 요새화",
    "Fungal fortify",
    any_turn,
    perform_fungus_fortify
);
fungal_attack!(
    FUNGAL_TRAIL,
    "FUNGAL_TRAIL",
    "균류 흔적",
    "Fungal trail",
    any_turn,
    perform_fungal_trail
);
pub(in crate::world) static FUNGUS_ADVANCED: NamedAttack = NamedAttack {
    handles: Handles::Id("FUNGUS_ADVANCED"),
    wave: gates::FUNGUS_ADVANCED_OPTIONS,
    name: AttackText::new("진화된 포자 살포", "Advanced fungal spread"),
    accepts: always,
    cooldown: declared,
    prepare: any_turn,
    perform: perform_fungus_advanced,
    switches_off: false,
    memory: None,
};
fungal_attack!(PLANT, "PLANT", "착근", "Plant", any_turn, perform_plant);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, Calendar, MapSpec, Survivor, Wave};
    use serde_json::json;

    fn arena(wave: Wave, rows: serde_json::Value) -> World<'static> {
        let data = data();
        let spec: MapSpec = serde_json::from_value(rows).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.seed_combat(42);
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_combat().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
            .unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
        w.enable_mutations(&[]).unwrap();
        w
    }

    fn spawn(w: &mut World<'static>, id: &str, at: Point) -> usize {
        let def = w.map.catalog().monster_definition(id).unwrap();
        let idx = w.zombies.len();
        w.zombies.push(Monster::from_definition(idx, at, def));
        w.zombies[idx].spawn_index
    }

    /// `fungal_death` only fires for monsters with `death_function: ["FUNGUS"]`
    /// and stays inert on `0.209.0`.
    #[test]
    fn fungal_death_respects_death_functions_and_wave() {
        let layout = json!({
            "rows": [".....", ".....", ".....", ".....", "....."],
            "fill_ter": "t_dirt"
        });
        // Non-FUNGUS death_function monsters must NOT spawn spores or noise.
        for id in [
            "mon_spore",
            "mon_fungal_wall",
            "mon_fungal_hedgerow",
            "mon_fungaloid_young",
        ] {
            let mut w = arena(Wave::CURRENT, layout.clone());
            let slot = spawn(&mut w, id, Point { x: 2, y: 1 });
            let idx = w.monster_index(slot).unwrap();
            let actor = w.zombies[idx].clone();
            fungal_death(&mut w, &actor);
            let spores = w
                .zombies
                .iter()
                .filter(|m| m.kind.id() == SPORE_ID && m.spawn_index != slot)
                .count();
            assert_eq!(spores, 0, "{id} should not trigger fungal_death");
        }
        // On 0.209.0, even mon_fungaloid is inert.
        if let Some(old) = Wave::of_release("0.209.0") {
            let mut w = arena(old, layout.clone());
            let slot = spawn(&mut w, "mon_fungaloid", Point { x: 2, y: 1 });
            let idx = w.monster_index(slot).unwrap();
            let actor = w.zombies[idx].clone();
            fungal_death(&mut w, &actor);
            let spores = w.zombies.iter().filter(|m| m.kind.id() == SPORE_ID).count();
            assert_eq!(spores, 0, "0.209.0 must keep fungal_death inert");
        }
        // On Wave::CURRENT, mon_fungaloid carries death_function ["FUNGUS"] and fires.
        let mut w = arena(Wave::CURRENT, layout);
        let slot = spawn(&mut w, "mon_fungaloid", Point { x: 2, y: 1 });
        let idx = w.monster_index(slot).unwrap();
        assert!(w.zombies[idx]
            .definition
            .unwrap()
            .life
            .death_functions
            .contains("FUNGUS"));
        let actor = w.zombies[idx].clone();
        fungal_death(&mut w, &actor);
        let changed_or_spored = w.zombies.iter().any(|m| m.kind.id() == SPORE_ID)
            || points_in_radius(&w, Point { x: 2, y: 1 }, 1)
                .into_iter()
                .any(|p| w.is_fungal_terrain(p));
        assert!(
            changed_or_spored,
            "mon_fungaloid death should spread spores or fungus"
        );
    }

    fn arena_with_infections(seed: u64, mutations: &[&str]) -> World<'static> {
        let layout = json!({
            "rows": [".....", ".....", ".....", ".....", "....."],
            "fill_ter": "t_dirt"
        });
        let data = data();
        let spec: MapSpec = serde_json::from_value(layout).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(seed);
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), seed)
            .unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
            .unwrap();
        w.enable_lifecycle(seed).unwrap();
        w.enable_fungal_monsters().unwrap();
        w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
        w.enable_mutations(mutations).unwrap();
        w.enable_fungal_infections().unwrap();
        w
    }

    /// `FUNGUS_INJECT` hurts an unarmored survivor and can infect them; `M_IMMUNE` blocks infection.
    #[test]
    fn fungus_inject_infects_unarmored_and_respects_immunity() {
        let decl = AttackDeclaration {
            id: "FUNGUS_INJECT".into(),
            actor: None,
            cooldown: 10,
            settings: serde_json::Value::Null,
        };
        let mut infected = false;
        for seed in 1..40_u64 {
            let mut w = arena_with_infections(seed, &[]);
            let slot = spawn(&mut w, "mon_fungal_tendril", Point { x: 2, y: 1 });
            let turn = Turn {
                slot,
                now: 0,
                foe: Some(Target::Player),
                attack: &decl,
            };
            let plan = (FUNGUS_INJECT.prepare)(&w, &turn).unwrap();
            assert_eq!(
                (FUNGUS_INJECT.perform)(&mut w, &turn, &plan),
                Performed::Yes
            );
            if w.fungal_infection().is_some() {
                infected = true;
                assert!(w.fungal_infection().unwrap().seconds >= 600);
                break;
            }
        }
        assert!(
            infected,
            "FUNGUS_INJECT should infect an unarmored survivor"
        );

        // With M_IMMUNE, infection must never occur across the same seeds.
        for seed in 1..20_u64 {
            let mut w = arena_with_infections(seed, &["M_IMMUNE"]);
            let slot = spawn(&mut w, "mon_fungal_tendril", Point { x: 2, y: 1 });
            let turn = Turn {
                slot,
                now: 0,
                foe: Some(Target::Player),
                attack: &decl,
            };
            let plan = (FUNGUS_INJECT.prepare)(&w, &turn).unwrap();
            let _ = (FUNGUS_INJECT.perform)(&mut w, &turn, &plan);
            assert!(w.fungal_infection().is_none());
        }
    }

    /// `FUNGUS_HAZE` places haze, `FUNGUS_BIG_BLOSSOM` clears fire/smoke into haze,
    /// `FUNGUS_GROWTH` updates both `kind` and `definition`, and `PLANT` removes the spore.
    #[test]
    fn haze_blossom_growth_plant_and_fortify_behave_as_bn() {
        let layout = json!({
            "rows": [
                "...........",
                "...........",
                "...........",
                "...........",
                "...........",
                "...........",
                "...........",
                "...........",
                "...........",
                "...........",
                "..........."
            ],
            "fill_ter": "t_dirt"
        });
        let dummy = AttackDeclaration {
            id: "FUNGUS_HAZE".into(),
            actor: None,
            cooldown: 10,
            settings: serde_json::Value::Null,
        };
        // Haze places FungalHaze.
        let mut w = arena(Wave::CURRENT, layout.clone());
        let slot = spawn(&mut w, "mon_fungal_blossom", Point { x: 5, y: 5 });
        let turn = Turn {
            slot,
            now: 0,
            foe: None,
            attack: &dummy,
        };
        let plan = (FUNGUS_HAZE.prepare)(&w, &turn).unwrap();
        assert_eq!((FUNGUS_HAZE.perform)(&mut w, &turn, &plan), Performed::Yes);
        assert!(w.field_at(Point { x: 5, y: 5 }, FieldKind::FungalHaze) > 0);

        // Big blossom clears fire & smoke and fills with haze.
        let mut w = arena(Wave::CURRENT, layout.clone());
        let slot = spawn(&mut w, "mon_fungaloid_seeder", Point { x: 5, y: 5 });
        let _ = w.add_field(Point { x: 6, y: 5 }, FieldKind::Fire, 2);
        let _ = w.add_field(Point { x: 7, y: 5 }, FieldKind::Smoke, 2);
        let mut decl = dummy.clone();
        decl.id = "FUNGUS_BIG_BLOSSOM".into();
        let turn = Turn {
            slot,
            now: 0,
            foe: None,
            attack: &decl,
        };
        let plan = (FUNGUS_BIG_BLOSSOM.prepare)(&w, &turn).unwrap();
        assert_eq!(
            (FUNGUS_BIG_BLOSSOM.perform)(&mut w, &turn, &plan),
            Performed::Yes
        );
        assert_eq!(w.field_at(Point { x: 6, y: 5 }, FieldKind::Fire), 0);
        assert_eq!(w.field_at(Point { x: 7, y: 5 }, FieldKind::Smoke), 0);
        assert_eq!(w.field_at(Point { x: 7, y: 5 }, FieldKind::FungalHaze), 3);

        // Growth updates both kind and definition to mon_fungaloid.
        let mut w = arena(Wave::CURRENT, layout.clone());
        let slot = spawn(&mut w, "mon_fungaloid_young", Point { x: 5, y: 5 });
        let mut decl = dummy.clone();
        decl.id = "FUNGUS_GROWTH".into();
        let turn = Turn {
            slot,
            now: 0,
            foe: None,
            attack: &decl,
        };
        let plan = (FUNGUS_GROWTH.prepare)(&w, &turn).unwrap();
        assert_eq!(
            (FUNGUS_GROWTH.perform)(&mut w, &turn, &plan),
            Performed::Yes
        );
        let m = &w.zombies[w.monster_index(slot).unwrap()];
        assert_eq!(m.kind.id(), ADULT_ID);
        assert_eq!(m.definition.unwrap().id, ADULT_ID);
        let snap = w.snapshot().unwrap();
        let mut resumed = arena(Wave::CURRENT, layout.clone());
        spawn(&mut resumed, "mon_fungaloid_young", Point { x: 5, y: 5 });
        resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(resumed.zombies[0].kind.id(), ADULT_ID);

        // Plant removes the spore without triggering fungal_death spores.
        let mut w = arena(Wave::CURRENT, layout.clone());
        let slot = spawn(&mut w, "mon_spore", Point { x: 5, y: 5 });
        let mut decl = dummy.clone();
        decl.id = "PLANT".into();
        let turn = Turn {
            slot,
            now: 0,
            foe: None,
            attack: &decl,
        };
        let plan = (PLANT.prepare)(&w, &turn).unwrap();
        assert_eq!((PLANT.perform)(&mut w, &turn, &plan), Performed::Yes);
        assert!(w.monster_index(slot).is_none());

        // Fortify spawns hedgerows on first use, then tendril (or pierces) when fortified at dist 4..11.
        let mut w = arena(Wave::CURRENT, layout);
        let slot = spawn(&mut w, "mon_fungaloid_tower", Point { x: 8, y: 2 });
        let mut decl = dummy;
        decl.id = "FUNGUS_FORTIFY".into();
        let turn = Turn {
            slot,
            now: 0,
            foe: None,
            attack: &decl,
        };
        let plan = (FUNGUS_FORTIFY.prepare)(&w, &turn).unwrap();
        assert_eq!(
            (FUNGUS_FORTIFY.perform)(&mut w, &turn, &plan),
            Performed::Yes
        );
        assert!(w.zombies.iter().any(|m| m.kind.id() == HEDGEROW_ID));
        let hp_before = w.hp();
        let plan = (FUNGUS_FORTIFY.prepare)(&w, &turn).unwrap();
        let res = (FUNGUS_FORTIFY.perform)(&mut w, &turn, &plan);
        assert_eq!(res, Performed::Yes);
        assert!(
            w.zombies.iter().any(|m| m.kind.id() == TENDRIL_ID) || w.hp() < hp_before,
            "second fortify at dist 6 should spawn a tendril or pierce the survivor"
        );
    }

    /// Fungalized floor, wall and furniture persist across snapshot save/restore.
    #[test]
    fn fungalized_floor_wall_and_furniture_persist_across_restore() {
        let layout = json!({
            "rows": ["#....", ".f...", ".....", ".....", "....."],
            "fill_ter": "t_dirt",
            "terrain": {"#": "t_wall_wood"},
            "furniture": {"f": "f_chair"}
        });
        let mut w = arena(Wave::CURRENT, layout.clone());
        assert!(w.force_fungalize_tile(Point { x: 0, y: 0 }));
        assert!(w.force_fungalize_tile(Point { x: 1, y: 1 }));
        assert!(w.force_fungalize_tile(Point { x: 3, y: 3 }));
        let snap = w.snapshot().unwrap();
        let mut restored = arena(Wave::CURRENT, layout);
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert_eq!(
            restored.map.at(Point { x: 0, y: 0 }).unwrap().terrain.id,
            "t_fungus_wall"
        );
        assert_eq!(
            restored
                .map
                .at(Point { x: 1, y: 1 })
                .unwrap()
                .furniture
                .unwrap()
                .id,
            "f_fungal_mass"
        );
        assert_eq!(
            restored.map.at(Point { x: 3, y: 3 }).unwrap().terrain.id,
            "t_fungus"
        );
    }

    /// `THRESH_MYCUS` prevents `FUNGUS_INJECT` from hurting or infecting the
    /// survivor.
    #[test]
    fn mycus_truce_blocks_fungus_inject() {
        let layout = json!({
            "rows": [".....", ".....", ".....", ".....", "....."],
            "fill_ter": "t_dirt"
        });
        let data = data();
        let spec: MapSpec = serde_json::from_value(layout).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(42);
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_combat().unwrap();
        w.enable_mutations(&["THRESH_MYCUS"]).unwrap();
        let slot = spawn(&mut w, "mon_fungal_tendril", Point { x: 2, y: 1 });
        let hp_before = w.hp();
        let decl = AttackDeclaration {
            id: "FUNGUS_INJECT".into(),
            actor: None,
            cooldown: 10,
            settings: serde_json::Value::Null,
        };
        let turn = Turn {
            slot,
            now: 0,
            foe: Some(Target::Player),
            attack: &decl,
        };
        let plan = (FUNGUS_INJECT.prepare)(&w, &turn).unwrap();
        assert_eq!(
            (FUNGUS_INJECT.perform)(&mut w, &turn, &plan),
            Performed::Yes
        );
        assert_eq!(w.hp(), hp_before);
    }

    /// What: live `try_named_attack` turns for `FUNGUS_GROWTH` and the 1/100
    /// `PLANT` spore-to-young transform do not write old attack IDs back onto
    /// the transformed actor, and `grown_form` rejects invalid targets and
    /// closed waves. Why: `#257` — returning `Performed::No` made `named_turn`
    /// call `not_performed`, failing `AttackStates::validate` on restore.
    /// How: run `try_named_attack` for both transforms, restore snapshots,
    /// tamper `grown_form`, and test `0.209.0`.
    #[test]
    fn growth_and_plant_live_turns_restore_and_reject_invalid_grown_form() {
        let layout = json!({
            "rows": [".....", ".....", ".....", ".....", "....."],
            "fill_ter": "t_dirt"
        });
        let pos = Point { x: 3, y: 2 };

        // Live FUNGUS_GROWTH through try_named_attack.
        let mut w = arena(Wave::CURRENT, layout.clone());
        let slot = spawn(&mut w, "mon_fungaloid_young", pos);
        assert_eq!(
            w.try_named_attack(slot, 0, None),
            super::super::NamedTurn::Acted
        );
        assert_eq!(w.zombies[0].kind.id(), ADULT_ID);
        assert!(
            w.zombies[0].timers.state.attacks.is_none()
                || serde_json::to_value(&w.zombies[0].timers).unwrap()["state"]["attacks"]
                    ["FUNGUS_GROWTH"]
                    .is_null()
        );
        let snap = w.snapshot().unwrap();
        let mut resumed = arena(Wave::CURRENT, layout.clone());
        spawn(&mut resumed, "mon_fungaloid_young", pos);
        resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(resumed.zombies[0].kind.id(), ADULT_ID);

        // Tampered target is rejected on restore.
        let mut bad_val = serde_json::to_value(&snap).unwrap();
        bad_val["zones"][0]["monsters"][0]["timers"]["grown_form"] = json!("mon_zombie_hulk");
        let bad_snap: crate::WorldSnapshot = serde_json::from_value(bad_val).unwrap();
        let mut resumed_bad = arena(Wave::CURRENT, layout.clone());
        spawn(&mut resumed_bad, "mon_fungaloid_young", pos);
        assert!(resumed_bad
            .restore_snapshot(&bad_snap, |_| unreachable!())
            .is_err());

        // Closed wave 0.209.0 rejects grown_form.
        let mut old_w = arena(Wave::of_release("0.209.0").unwrap(), layout.clone());
        spawn(&mut old_w, "mon_fungaloid_young", pos);
        let mut old_val = serde_json::to_value(old_w.snapshot().unwrap()).unwrap();
        old_val["zones"][0]["monsters"][0]["timers"] =
            json!({"ready": {}, "holding_until": 0, "grown_form": ADULT_ID});
        let old_snap: crate::WorldSnapshot = serde_json::from_value(old_val).unwrap();
        assert!(old_w
            .restore_snapshot(&old_snap, |_| unreachable!())
            .is_err());

        // Live 1/100 PLANT transform through try_named_attack on fungal terrain.
        let fungal_layout = json!({
            "rows": [".....", ".....", ".....", ".....", "....."],
            "fill_ter": "t_fungus"
        });
        let plant_world = |seed: u64| {
            // Vanilla `game_balance.jsonc` sets MON_FUNGALOID_YOUNG_ALLOWED=false;
            // keep testing the pre-#376 1/100 PLANT transform snapshot round-trip here.
            let mut w = arena(Wave::of_release("0.239.0").unwrap(), fungal_layout.clone());
            w.seed_combat(seed);
            spawn(&mut w, "mon_spore", pos);
            w
        };
        let mut hit = None;
        for seed in 0..500_u64 {
            let mut w = plant_world(seed);
            assert!(w.is_fungal_terrain(pos));
            let slot = w.zombies[0].spawn_index;
            assert_eq!(
                w.try_named_attack(slot, 0, None),
                super::super::NamedTurn::Acted
            );
            if w.zombies.iter().any(|m| m.kind.id() == YOUNG_ID) {
                hit = Some((seed, w));
                break;
            }
        }
        let (seed, w) = hit.expect("seed producing 1/100 PLANT transform");
        assert!(
            w.zombies[0].timers.state.attacks.is_none()
                || serde_json::to_value(&w.zombies[0].timers).unwrap()["state"]["attacks"]["PLANT"]
                    .is_null()
        );
        let snap = w.snapshot().unwrap();
        let mut resumed = plant_world(seed);
        resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(resumed.zombies[0].kind.id(), YOUNG_ID);
    }

    /// `FUNGUS_HAZE` populates radius 3 in one batched field-area write, and
    /// `FUNGUS_BIG_BLOSSOM` triggers `firealarm` mid-loop: squares before the
    /// fire stay clear of haze, while squares from the fire onward lose fire
    /// and smoke and receive intensity-3 haze.
    #[test]
    fn fungus_haze_and_big_blossom_batch_fields_accurately() {
        let layout = json!({
            "rows": vec!["........."; 9],
            "fill_ter": "t_dirt"
        });
        let mut w = arena(Wave::CURRENT, layout.clone());
        let slot = spawn(&mut w, "mon_fungaloid", Point { x: 4, y: 4 });
        let decl = AttackDeclaration {
            id: "FUNGUS_HAZE".into(),
            actor: None,
            cooldown: 10,
            settings: serde_json::Value::Null,
        };
        let turn = Turn {
            slot,
            now: 0,
            foe: None,
            attack: &decl,
        };
        let plan = Plan {
            cost: 100,
            target: None,
            square: None,
        };
        assert_eq!(perform_fungus_haze(&mut w, &turn, &plan), Performed::Yes);
        for p in points_in_radius(&w, Point { x: 4, y: 4 }, 3) {
            let intensity = w.field_at(p, FieldKind::FungalHaze);
            assert!(
                (1..=2).contains(&intensity),
                "expected haze on {p:?}, got {intensity}"
            );
        }

        let mut blossom = arena(Wave::CURRENT, layout);
        let bslot = spawn(&mut blossom, "mon_fungaloid", Point { x: 4, y: 4 });
        let area = points_in_radius(&blossom, Point { x: 4, y: 4 }, 6);
        let trigger_pos = area[area.len() / 2];
        let before_pos = area[0];
        let after_pos = *area.last().unwrap();
        blossom.add_field(trigger_pos, FieldKind::Fire, 1).unwrap();
        blossom.add_field(after_pos, FieldKind::Smoke, 2).unwrap();
        let bturn = Turn {
            slot: bslot,
            now: 0,
            foe: None,
            attack: &decl,
        };
        assert_eq!(
            perform_fungus_big_blossom(&mut blossom, &bturn, &plan),
            Performed::Yes
        );
        assert_eq!(blossom.field_at(before_pos, FieldKind::FungalHaze), 0);
        assert_eq!(blossom.field_at(trigger_pos, FieldKind::Fire), 0);
        assert_eq!(blossom.field_at(trigger_pos, FieldKind::FungalHaze), 3);
        assert_eq!(blossom.field_at(after_pos, FieldKind::Smoke), 0);
        assert_eq!(blossom.field_at(after_pos, FieldKind::FungalHaze), 3);
    }

    /// Checks: `FUNGUS_ADVANCED` registers and spawns spores in-wave,
    /// `FUNGUS_SPORE_CREATURES_THRESHOLD = 0` suppresses spawns,
    /// `MON_FUNGALOID_YOUNG_ALLOWED = false` prevents `PLANT` maturation,
    /// `FUNGUS_SPREAD_ON_FLAT_TILES_ALLOWED = false` blocks `FLAT` conversion,
    /// and pre-gate `0.241.0` excludes `FUNGUS_ADVANCED` from rule lookup,
    /// import validation, and execution. Why: `#376`.
    /// How: build custom-option catalogs over minimal terrain/monster records.
    #[test]
    fn dangerous_fungi_advanced_attack_and_options_apply_in_wave() {
        let base_records = json!([
            {"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2,"flags":["TRANSPARENT","DIGGABLE"]},
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
            {"type":"terrain","id":"t_fungus","name":"fungus","symbol":".","move_cost":2,"flags":["TRANSPARENT","FUNGUS"]},
            {"type":"terrain","id":"t_fungus_floor_in","name":"fungus floor","symbol":".","move_cost":2,"flags":["TRANSPARENT","FUNGUS"]},
            {"type":"MONSTER","id":"mon_spore","name":"spore","hp":5,"speed":100,"symbol":"o","color":"white","death_function":["DISINTEGRATE"]},
            {"type":"MONSTER","id":"mon_fungaloid","name":"fungaloid","hp":80,"speed":100,"symbol":"F","color":"white","death_function":["FUNGUS"]},
            {"type":"MONSTER","id":"mon_fungaloid_young","name":"young","hp":40,"speed":100,"symbol":"f","color":"white"},
            {"type":"EXTERNAL_OPTION","name":"MON_FUNGALOID_YOUNG_ALLOWED","stype":"bool","value":false},
            {"type":"EXTERNAL_OPTION","name":"FUNGUS_SPREAD_ON_FLAT_TILES_ALLOWED","stype":"bool","value":false},
            {"type":"EXTERNAL_OPTION","name":"MON_FUNGALOID_YOUNG_SPAWN_BASE_RATE","stype":"int","value":1},
            {"type":"EXTERNAL_OPTION","name":"MON_FUNGALOID_YOUNG_SPAWN_BUBBLE_CREATURES_DIVIDER","stype":"int","value":1},
            {"type":"EXTERNAL_OPTION","name":"FUNGUS_SPORE_CHANCE","stype":"float","value":1.0},
            {"type":"EXTERNAL_OPTION","name":"FUNGUS_ADVANCED_CREATURES_THRESHOLD","stype":"int","value":20},
            {"type":"EXTERNAL_OPTION","name":"FUNGUS_SPORE_CREATURES_THRESHOLD","stype":"int","value":200}
        ]);
        let custom = Catalog::from_json(&base_records.to_string()).unwrap();
        assert!(custom.options().without_effect(&[]).next().is_none());

        fn make<'a>(cat: &'a Catalog, wave: Wave, ter: &str) -> World<'a> {
            let spec: MapSpec = serde_json::from_value(
                json!({"rows":[".....",".....",".....",".....","....."],"fill_ter":ter}),
            )
            .unwrap();
            let mut w = World::new(spec.build(cat).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.seed_combat(42);
            w.set_survivor(Survivor::new(cat)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_needs().unwrap();
            w.enable_combat().unwrap();
            w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
                .unwrap();
            w.enable_thermoregulation().unwrap();
            w.enable_hazard_fields().unwrap();
            w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
                .unwrap();
            w.enable_lifecycle(42).unwrap();
            w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
            w.enable_mutations(&[]).unwrap();
            let def = cat.monster_definition("mon_fungaloid").unwrap();
            w.zombies
                .push(Monster::from_definition(0, Point { x: 2, y: 2 }, def));
            w
        }
        let decl = AttackDeclaration {
            id: "FUNGUS_ADVANCED".into(),
            actor: None,
            cooldown: 10,
            settings: serde_json::Value::Null,
        };

        // FUNGUS_ADVANCED spawns spores at spore_chance=1.0 in-wave.
        let mut w = make(&custom, Wave::CURRENT, "t_dirt");
        let turn = Turn {
            slot: w.zombies[0].spawn_index,
            now: 0,
            foe: None,
            attack: &decl,
        };
        let plan = (FUNGUS_ADVANCED.prepare)(&w, &turn).unwrap();
        assert_eq!(
            (FUNGUS_ADVANCED.perform)(&mut w, &turn, &plan),
            Performed::Yes
        );
        assert!(w.zombies.iter().any(|m| m.kind.id() == SPORE_ID));

        // FUNGUS_ADVANCED is gated out of rule lookup and import validation on 0.241.0.
        let fungal_def = custom.monster_definition("mon_fungaloid").unwrap();
        let pre_gate = Wave::of_release("0.241.0").unwrap();
        assert!(
            super::super::named::rule_in_wave(&custom, fungal_def, &decl, Some(pre_gate)).is_none(),
            "FUNGUS_ADVANCED must not match before gates::FUNGUS_ADVANCED_OPTIONS"
        );
        assert!(
            super::super::named::import_limit(&custom, fungal_def, &decl, Some(pre_gate)).is_none(),
            "FUNGUS_ADVANCED must not impose an import_limit before gates::FUNGUS_ADVANCED_OPTIONS"
        );
        assert!(
            super::super::named::rule_in_wave(&custom, fungal_def, &decl, Some(Wave::CURRENT))
                .is_some(),
            "FUNGUS_ADVANCED must match on Wave::CURRENT"
        );

        // Pre-gate 0.241.0 leaves FUNGUS_ADVANCED inert even if invoked directly.
        let mut old = make(&custom, pre_gate, "t_dirt");
        let oturn = Turn {
            slot: old.zombies[0].spawn_index,
            now: 0,
            foe: None,
            attack: &decl,
        };
        let oplan = (FUNGUS_ADVANCED.prepare)(&old, &oturn).unwrap();
        assert_eq!(
            (FUNGUS_ADVANCED.perform)(&mut old, &oturn, &oplan),
            Performed::No
        );

        // FLAT spread blocked when FUNGUS_SPREAD_ON_FLAT_TILES_ALLOWED = false.
        let mut flat = make(&custom, Wave::CURRENT, "t_floor");
        let mut rng = Random(7);
        for _ in 0..50 {
            assert!(!flat.fungalize_tile(Point { x: 2, y: 2 }, 10, &mut rng));
        }
        assert_eq!(
            flat.map.at(Point { x: 2, y: 2 }).unwrap().terrain.id,
            "t_floor"
        );

        // MON_FUNGALOID_YOUNG_ALLOWED = false blocks PLANT maturation.
        let mut no_young = make(&custom, Wave::CURRENT, "t_fungus");
        let ydef = custom.monster_definition("mon_spore").unwrap();
        no_young.zombies[0] = Monster::from_definition(0, Point { x: 2, y: 2 }, ydef);
        let pdecl = AttackDeclaration {
            id: "PLANT".into(),
            actor: None,
            cooldown: 10,
            settings: serde_json::Value::Null,
        };
        let pturn = Turn {
            slot: no_young.zombies[0].spawn_index,
            now: 0,
            foe: None,
            attack: &pdecl,
        };
        let pplan = (PLANT.prepare)(&no_young, &pturn).unwrap();
        let _ = (PLANT.perform)(&mut no_young, &pturn, &pplan);
        assert!(!no_young.zombies.iter().any(|m| m.kind.id() == YOUNG_ID));

        // MON_FUNGALOID_YOUNG_ALLOWED = true enables PLANT maturation in-wave.
        let mut yes_young_records = base_records.clone();
        for row in yes_young_records.as_array_mut().unwrap() {
            if row["name"] == "MON_FUNGALOID_YOUNG_ALLOWED" {
                row["value"] = json!(true);
            }
            if row["name"] == "MON_FUNGALOID_YOUNG_SPAWN_BUBBLE_CREATURES_DIVIDER" {
                row["value"] = json!(2);
            }
        }
        let yes_young = Catalog::from_json(&yes_young_records.to_string()).unwrap();
        let mut matured = make(&yes_young, Wave::CURRENT, "t_fungus");
        let ydef2 = yes_young.monster_definition("mon_spore").unwrap();
        matured.zombies[0] = Monster::from_definition(0, Point { x: 2, y: 2 }, ydef2);
        let mturn = Turn {
            slot: matured.zombies[0].spawn_index,
            now: 0,
            foe: None,
            attack: &pdecl,
        };
        let mplan = (PLANT.prepare)(&matured, &mturn).unwrap();
        let _ = (PLANT.perform)(&mut matured, &mturn, &mplan);
        assert!(matured.zombies.iter().any(|m| m.kind.id() == YOUNG_ID));

        // FUNGUS_SPORE_CREATURES_THRESHOLD = 0 blocks spore spawns.
        let mut zero_cap_records = base_records;
        zero_cap_records.as_array_mut().unwrap().push(json!({"type":"EXTERNAL_OPTION","name":"FUNGUS_SPORE_CREATURES_THRESHOLD","stype":"int","value":0}));
        let zero_cap = Catalog::from_json(&zero_cap_records.to_string()).unwrap();
        let mut capped = make(&zero_cap, Wave::CURRENT, "t_dirt");
        let mut rng = Random(1);
        assert!(
            !fungalize_spot(&mut capped, Point { x: 3, y: 2 }, 100, &mut rng)
                || !capped.zombies.iter().any(|m| m.kind.id() == SPORE_ID)
        );
    }
}
