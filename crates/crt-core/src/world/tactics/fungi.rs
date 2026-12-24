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
        settlement::DEFAULT_GROWTH,
    },
    BodyPart, Catalog, DamageType, DamageUnit, FieldKind, Monster, MonsterDefinition, Point,
};

const SPORE_ID: &str = "mon_spore";
const FUNGAL_WALL_ID: &str = "mon_fungal_wall";
const YOUNG_ID: &str = "mon_fungaloid_young";
const ADULT_ID: &str = "mon_fungaloid";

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
    let occupied = pos == world.player
        || world.zombies.iter().any(|m| m.hp > 0 && m.position == pos)
        || world.npcs().any(|n| n.alive() && n.position == pos);
    let passable = world.map.standing_cost(pos).is_some();

    if pos == world.player {
        if !has_mycus_truce(world) && !world.has_mutation("M_IMMUNE") && rolls.below(10) == 0 {
            let _ = world.make_fungus(pos);
            return true;
        }
        return false;
    }
    if !occupied
        && passable
        && spore_chance_pct > 0
        && rolls.below(100) < spore_chance_pct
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

fn perform_fungus_haze(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Some(idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[idx].position;
    world.noise(pos, 60, world.elapsed_moves);
    if world.environment.is_some() {
        let mut rolls = world.combat_state().rolls;
        for p in points_in_radius(world, pos, 3) {
            let level = 1 + rolls.below(2) as u8;
            let _ = world.add_field(p, FieldKind::FungalHaze, level);
        }
        world.combat_state().rolls = rolls;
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
        for &p in &area {
            if world.field_at(p, FieldKind::Fire) > 0 {
                firealarm = true;
            }
            if firealarm {
                world.clear_field(p, FieldKind::Fire);
                world.clear_field(p, FieldKind::Smoke);
                let _ = world.add_field(p, FieldKind::FungalHaze, 3);
            }
        }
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

fn hurt_player_cut(world: &mut World<'_>, amount: u16) {
    let units = vec![DamageUnit {
        kind: DamageType::Cut,
        amount,
        penetration: 0,
    }];
    let guard = world.incoming_guard(
        world.elapsed_moves,
        BodyPart::Torso,
        &units,
        &world.current_bonuses(),
        true,
    );
    let report = AttackReport::new(Combatant::Player, Combatant::Player, 0, 0);
    world.resolve_incoming(report, BodyPart::Torso, units, false, Some(100), guard);
}

fn perform_fungus_inject(world: &mut World<'_>, _turn: &Turn<'_>, plan: &Plan) -> Performed {
    if has_mycus_truce(world) {
        return Performed::Yes;
    }
    let Some(Target::Player) = plan.target else {
        return Performed::No;
    };
    let mut rolls = world.combat_state().rolls;
    let dam = 5 + rolls.below(7) as u16;
    world.combat_state().rolls = rolls;
    hurt_player_cut(world, dam);
    let mut rolls = world.combat_state().rolls;
    let denom = (10_i32 - i32::from(dam)).max(1) as u64;
    if dam > 0 && rolls.below(denom) == 0 && !world.has_mutation("M_IMMUNE") {
        let _ = world.make_fungus(world.player);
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
    let dam = 7 + rolls.below(10) as u16;
    world.combat_state().rolls = rolls;
    match target {
        Target::Player => {
            hurt_player_cut(world, dam);
        }
        Target::Monster(slot) => {
            if let Some(idx) = world.monster_index(slot) {
                let mut blasts = BlastQueue::default();
                world.strike_as(idx, u32::from(dam), KillCredit::Other, &mut blasts);
                blasts.resolve(world);
            }
        }
        Target::Resident(id) => {
            world.hurt_npc(id, dam);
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
    let Some(def) = world.map.catalog().monster_definition(ADULT_ID) else {
        return Performed::No;
    };
    world.zombies[idx].definition = Some(def);
    world.zombies[idx].hp = def.hp;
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
    for p in points_in_radius(world, pos, 1) {
        let occupied = p == world.player
            || world.zombies.iter().any(|m| m.hp > 0 && m.position == p)
            || world.npcs().any(|n| n.alive() && n.position == p);
        if !occupied
            && world.map.standing_cost(p).is_some()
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
    let mut rolls = world.combat_state().rolls;
    let mut did = false;
    for p in points_in_radius(world, pos, 2) {
        if p != pos && world.fungalize_tile(p, DEFAULT_GROWTH, &mut rolls) {
            did = true;
        }
    }
    world.combat_state().rolls = rolls;
    if did {
        Performed::Yes
    } else {
        Performed::No
    }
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
    let _ = world.spread_fungus(pos, &mut rolls);
    world.combat_state().rolls = rolls;
    if world.is_fungal_terrain(pos) && world.lifecycle_enabled() {
        let _ = world.give_birth(
            &FUNGAL_YOUNG,
            Newborn {
                kind: YOUNG_ID,
                maker: None,
                side: Side::Wild,
                position: pos,
            },
        );
    }
    if let Some(idx) = world.monster_index(turn.slot) {
        let hp = world.zombies[idx].hp;
        let mut blasts = BlastQueue::default();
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
    if !def.species.contains("FUNGUS") {
        return;
    }
    let pos = actor.position;
    world.noise(pos, 60, world.elapsed_moves);
    let mut rolls = Random(
        world.elapsed_moves ^ (actor.spawn_index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15),
    );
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

    /// Every one of the 10 fungal attacks executes cleanly through its `perform`
    /// hook on its shipped BN monster.
    #[test]
    fn all_ten_fungal_attacks_execute_cleanly() {
        let layout = json!({
            "rows": [".....", ".....", ".....", ".....", "....."],
            "fill_ter": "t_dirt"
        });
        let dummy_decl = AttackDeclaration {
            id: "FUNGUS".into(),
            actor: None,
            cooldown: 10,
            settings: serde_json::Value::Null,
        };
        let cases: &[(&str, &str, &NamedAttack, Option<Target>)] = &[
            ("mon_fungaloid", "FUNGUS", &FUNGUS, None),
            ("mon_fungal_blossom", "FUNGUS_HAZE", &FUNGUS_HAZE, None),
            (
                "mon_fungaloid_seeder",
                "FUNGUS_BIG_BLOSSOM",
                &FUNGUS_BIG_BLOSSOM,
                None,
            ),
            (
                "mon_fungal_tendril",
                "FUNGUS_INJECT",
                &FUNGUS_INJECT,
                Some(Target::Player),
            ),
            (
                "mon_fungal_hedgerow",
                "FUNGUS_BRISTLE",
                &FUNGUS_BRISTLE,
                Some(Target::Player),
            ),
            ("mon_fungaloid_young", "FUNGUS_GROWTH", &FUNGUS_GROWTH, None),
            ("mon_fungaloid_queen", "FUNGUS_SPROUT", &FUNGUS_SPROUT, None),
            (
                "mon_fungaloid_tower",
                "FUNGUS_FORTIFY",
                &FUNGUS_FORTIFY,
                None,
            ),
            ("mon_spider_fungus", "FUNGAL_TRAIL", &FUNGAL_TRAIL, None),
            ("mon_spore", "PLANT", &PLANT, None),
        ];
        for (mon_id, atk_id, rule, foe) in cases {
            let mut w = arena(Wave::CURRENT, layout.clone());
            let slot = spawn(&mut w, mon_id, Point { x: 2, y: 1 });
            let mut decl = dummy_decl.clone();
            decl.id = (*atk_id).into();
            let turn = Turn {
                slot,
                now: 0,
                foe: *foe,
                attack: &decl,
            };
            let plan = (rule.prepare)(&w, &turn).expect(atk_id);
            let _ = (rule.perform)(&mut w, &turn, &plan);
        }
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
}
