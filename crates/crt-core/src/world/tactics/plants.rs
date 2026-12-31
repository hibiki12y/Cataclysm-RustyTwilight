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

fn can_place_tree(world: &World<'_>, p: Point) -> bool {
    p != world.player
        && world.vehicle_at(p).is_none()
        && world.npc_at(p).is_none()
        && !world.zombies.iter().any(|m| m.position == p)
        && !world.instances().any(|item| item.position == Some(p))
}

fn set_terrain(world: &mut World<'_>, p: Point, ter_id: &str) {
    if !world.settlement_enabled() {
        return;
    }
    let Some(mut cell) = world.map.at(p) else {
        return;
    };
    let Some(ter) = world.map.catalog().terrain(ter_id) else {
        return;
    };
    cell.terrain = ter;
    world.edit_site(p, cell);
}

fn plant_hit_player(world: &mut World<'_>, attacker_id: &str, units: Vec<DamageUnit>) {
    let report = AttackReport::new(
        Combatant::Monster(attacker_id.to_owned()),
        Combatant::Player,
        10,
        0,
    );
    world.resolve_incoming(
        report,
        BodyPart::Torso,
        units,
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
        cost: 200,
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
    // BN mattack::vine (src/monattack.cpp:1672-1678): 8 cut + 8 bash.
    plant_hit_player(
        world,
        &attacker_id,
        vec![
            DamageUnit {
                kind: DamageType::Cut,
                amount: 8,
                penetration: 0,
            },
            DamageUnit {
                kind: DamageType::Bash,
                amount: 8,
                penetration: 0,
            },
        ],
    );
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
    let mut rolls = world.combat_state().rolls;
    world.grow_plants(center, &attacker_id, friendly, &mut rolls);
    world.combat_state().rolls = rolls;
    Performed::Yes
}

impl World<'_> {
    /// `mattack::growplants` around `center`. The survivor is spared by a
    /// friendly grower.
    pub(in crate::world) fn grow_plants(
        &mut self,
        center: Point,
        attacker_id: &str,
        friendly: bool,
        rolls: &mut crate::random::Random,
    ) {
        for p in adjacent_tiles(self, center, 3) {
            let Some(cell) = self.map.at(p) else {
                continue;
            };
            let ter_id = cell.terrain.id.as_str();
            let diggable = cell.terrain.diggable
                || cell.terrain.flags.contains("TREE")
                || ter_id == "t_tree_young";
            if !diggable {
                continue;
            }
            let bashable = cell.terrain.flags.contains("BASHABLE");
            if bashable && rolls.below(3) == 0 {
                set_terrain(self, p, "t_dirtmound");
                continue;
            }
            if rolls.below(4) != 0 {
                if rolls.below(3) == 0 {
                    set_terrain(self, p, "t_underbrush");
                }
                continue;
            }
            if friendly && p == self.player {
                continue;
            }
            set_terrain(self, p, "t_tree_young");
            if p == self.player && self.combat_enabled() && !self.uncanny_evade(self.elapsed_moves)
            {
                let dmg = 10 + rolls.below(21) as u16;
                plant_hit_player(
                    self,
                    attacker_id,
                    vec![DamageUnit {
                        kind: DamageType::Stab,
                        amount: dmg,
                        penetration: 0,
                    }],
                );
            }
        }
        if rolls.below(5) == 0 {
            for p in adjacent_tiles(self, center, 5) {
                let Some(cell) = self.map.at(p) else {
                    continue;
                };
                let ter_id = cell.terrain.id.as_str();
                if ter_id != "t_tree_young" && ter_id != "t_underbrush" {
                    continue;
                }
                if friendly && p == self.player {
                    continue;
                }
                if ter_id == "t_tree_young" {
                    if can_place_tree(self, p) {
                        set_terrain(self, p, "t_tree");
                    }
                } else {
                    set_terrain(self, p, "t_tree_young");
                    if p == self.player
                        && self.combat_enabled()
                        && !self.uncanny_evade(self.elapsed_moves)
                    {
                        let dmg = 10 + rolls.below(21) as u16;
                        plant_hit_player(
                            self,
                            attacker_id,
                            vec![DamageUnit {
                                kind: DamageType::Stab,
                                amount: dmg,
                                penetration: 0,
                            }],
                        );
                    }
                }
            }
        }
    }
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

/// Returns whether `from` can transform into `target` through a live fungal
/// or triffid growth attack in the current rule wave. Shared between live
/// snapshot restore (`timers.grown_form`) and corpse validation (`#488`).
pub(in crate::world) fn valid_grown_form(world: &World<'_>, from: &str, target: &str) -> bool {
    let fungal = world.in_wave(gates::COMBAT_FUNGAL_ATTACKS)
        && ((from == "mon_fungaloid_young" && target == "mon_fungaloid")
            || (from == "mon_spore" && matches!(target, "mon_fungaloid_young" | "mon_fungaloid")));
    let triffid = world.in_wave(gates::COMBAT_PLANT_ATTACKS)
        && from == "mon_triffid_young"
        && target == "mon_triffid";
    fungal || triffid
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
    actor.timers.grown_form = Some("mon_triffid".to_owned());
    actor.restart_named_attacks(data, turn.now, wave);
    Performed::Yes
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::OnceLock};

    use serde_json::{json, Value};

    use super::*;
    use crate::{Catalog, MapSpec, Survivor, Wave};

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    fn bare(at: Point, spawns: &[(&str, Point)]) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["............"; 12],
            "fill_ter": "t_dirt",
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), at).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        for &(id, p) in spawns {
            w.spawn_monster(p, id).unwrap();
        }
        w
    }

    fn start(at: Point, spawns: &[(&str, Point)]) -> World<'static> {
        let mut w = bare(at, spawns);
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_lifecycle(42).unwrap();
        w
    }

    /// Regression (#547): `GROW_VINE` spawns `mon_creeper_vine` via
    /// `GROW_VINE_BIRTH` and round-trips cleanly through snapshots.
    #[test]
    fn grow_vine_spawns_and_round_trips_snapshot() {
        let spawns = [("mon_creeper_hub", Point { x: 5, y: 5 })];
        let mut w = start(Point { x: 0, y: 0 }, &spawns);
        let slot = w.zombies[0].spawn_index;
        let decl = w.zombies[0]
            .definition
            .unwrap()
            .tactics
            .declared
            .get("GROW_VINE")
            .unwrap()
            .clone();
        let turn = Turn {
            slot,
            now: 0,
            foe: None,
            attack: &decl,
        };
        let plan = prepare_grow_vine(&w, &turn).expect("plan");
        assert_eq!(perform_grow_vine(&mut w, &turn, &plan), Performed::Yes);
        let vines = w
            .zombies
            .iter()
            .filter(|m| m.kind.id() == "mon_creeper_vine")
            .count();
        assert!(
            (1..=8).contains(&vines),
            "expected 1..=8 vines, got {vines}"
        );
        let saved: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let mut into = start(Point { x: 0, y: 0 }, &spawns);
        into.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| {
            Ok(bare(Point { x: 0, y: 0 }, &spawns))
        })
        .unwrap();
        assert_eq!(into.zombies.len(), w.zombies.len());
    }

    /// Regression (#547): `VINE` costs 200 moves and deals 8 cut + 8 bash.
    #[test]
    fn vine_attack_deals_bn_cut_and_bash_damage() {
        let spawns = [("mon_creeper_vine", Point { x: 1, y: 0 })];
        let mut w = start(Point { x: 0, y: 0 }, &spawns);
        let before_hp = w.hp;
        let slot = w.zombies[0].spawn_index;
        let decl = crate::catalog::AttackDeclaration {
            id: "VINE".into(),
            actor: None,
            cooldown: 10,
            settings: serde_json::Value::Null,
        };
        let turn = Turn {
            slot,
            now: 0,
            foe: Some(crate::world::combat::Target::Player),
            attack: &decl,
        };
        let plan = prepare_vine(&w, &turn).expect("plan");
        assert_eq!(plan.cost, 200);
        assert_eq!(perform_vine(&mut w, &turn, &plan), Performed::Yes);
        assert!(w.hp < before_hp, "expected player damage");
    }

    /// Regression (#547): `GROWPLANTS` recognises `t_dirt` via
    /// `cell.terrain.diggable` and converts nearby tiles.
    #[test]
    fn growplants_modifies_diggable_dirt() {
        let spawns = [("mon_triffid_queen", Point { x: 5, y: 5 })];
        let mut w = start(Point { x: 0, y: 0 }, &spawns);
        w.enable_settlement(crate::Calendar::default()).unwrap();
        let slot = w.zombies[0].spawn_index;
        let decl = w.zombies[0]
            .definition
            .unwrap()
            .tactics
            .declared
            .get("GROWPLANTS")
            .unwrap()
            .clone();
        let turn = Turn {
            slot,
            now: 0,
            foe: None,
            attack: &decl,
        };
        let plan = prepare_growplants(&w, &turn).expect("plan");
        assert_eq!(perform_growplants(&mut w, &turn, &plan), Performed::Yes);
        let changed = adjacent_tiles(&w, Point { x: 5, y: 5 }, 3)
            .into_iter()
            .filter(|&p| w.map.at(p).is_some_and(|c| c.terrain.id != "t_dirt"))
            .count();
        assert!(changed > 0, "expected GROWPLANTS to alter t_dirt tiles");
    }

    /// Regression (#547): `TRIFFID_GROWTH` transforms `mon_triffid_young` into
    /// `mon_triffid` and restarts its named attacks.
    #[test]
    fn triffid_growth_transforms_to_adult() {
        let spawns = [("mon_triffid_young", Point { x: 5, y: 5 })];
        let mut w = start(Point { x: 0, y: 0 }, &spawns);
        let slot = w.zombies[0].spawn_index;
        let decl = w.zombies[0]
            .definition
            .unwrap()
            .tactics
            .declared
            .get("TRIFFID_GROWTH")
            .unwrap()
            .clone();
        let turn = Turn {
            slot,
            now: 0,
            foe: None,
            attack: &decl,
        };
        let plan = prepare_triffid_growth(&w, &turn).expect("plan");
        assert_eq!(perform_triffid_growth(&mut w, &turn, &plan), Performed::Yes);
        assert_eq!(w.zombies[0].kind.id(), "mon_triffid");
        let snap = w.snapshot().unwrap();
        let mut resumed = start(Point { x: 0, y: 0 }, &spawns);
        resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(resumed.zombies[0].kind.id(), "mon_triffid");
    }

    /// Regression (#488): killing a `mon_triffid_young` before growth leaves a
    /// young corpse, killing it after `TRIFFID_GROWTH` leaves a `mon_triffid`
    /// corpse that must restore cleanly, and tampered corpse species or stats
    /// must remain rejected with `invalid corpse` / `invalid burn damage`.
    #[test]
    fn grown_triffid_sprout_corpse_restores_and_rejects_tampering() {
        let spawns = [("mon_triffid_young", Point { x: 5, y: 5 })];

        // Control: kill before growth leaves mon_triffid_young corpse.
        let mut young = start(Point { x: 0, y: 0 }, &spawns);
        assert!(young.kill_monster(0));
        let young_snap = young.snapshot().unwrap();
        let mut young_resumed = start(Point { x: 0, y: 0 }, &spawns);
        young_resumed
            .restore_snapshot(&young_snap, |_| unreachable!())
            .expect("young triffid corpse must restore");
        assert_eq!(
            young_resumed.corpses().next().unwrap().monster,
            "mon_triffid_young"
        );

        // Grown branch: TRIFFID_GROWTH -> mon_triffid -> kill -> save -> restore.
        let mut grown = start(Point { x: 0, y: 0 }, &spawns);
        let slot = grown.zombies[0].spawn_index;
        let decl = grown.zombies[0]
            .definition
            .unwrap()
            .tactics
            .declared
            .get("TRIFFID_GROWTH")
            .unwrap()
            .clone();
        let turn = Turn {
            slot,
            now: 0,
            foe: None,
            attack: &decl,
        };
        let plan = prepare_triffid_growth(&grown, &turn).expect("plan");
        assert_eq!(
            perform_triffid_growth(&mut grown, &turn, &plan),
            Performed::Yes
        );
        assert!(grown.kill_monster(0));
        let grown_snap = grown.snapshot().unwrap();
        let mut grown_resumed = start(Point { x: 0, y: 0 }, &spawns);
        grown_resumed
            .restore_snapshot(&grown_snap, |_| unreachable!())
            .expect("grown triffid corpse must restore");
        assert_eq!(
            grown_resumed.corpses().next().unwrap().monster,
            "mon_triffid"
        );
        assert_eq!(
            serde_json::to_value(grown_resumed.snapshot().unwrap()).unwrap()["lifecycle"]["zones"]
                ["valley"]["changed"][slot.to_string()]["remains"]["monster"],
            json!("mon_triffid")
        );

        // Tamper: unrelated corpse species must still be rejected.
        let mut bad_species: Value = serde_json::to_value(&grown_snap).unwrap();
        bad_species["lifecycle"]["zones"]["valley"]["changed"][slot.to_string()]["remains"]
            ["monster"] = json!("mon_zombie_hulk");
        let bad_species: crate::WorldSnapshot = serde_json::from_value(bad_species).unwrap();
        let err = start(Point { x: 0, y: 0 }, &spawns)
            .restore_snapshot(&bad_species, |_| unreachable!())
            .unwrap_err();
        assert!(format!("{err:#}").contains("invalid corpse"), "{err:#}");

        // Tamper: burn damage above mon_triffid's own threshold is rejected,
        // while a value between mon_triffid_young (360) and mon_triffid (750)
        // is validated against the grown corpse species (`mon_triffid`).
        let mut ok_burn: Value = serde_json::to_value(&grown_snap).unwrap();
        ok_burn["lifecycle"]["zones"]["valley"]["changed"][slot.to_string()]["remains"]["burnt"] =
            json!(500);
        let ok_burn: crate::WorldSnapshot = serde_json::from_value(ok_burn).unwrap();
        start(Point { x: 0, y: 0 }, &spawns)
            .restore_snapshot(&ok_burn, |_| unreachable!())
            .expect("burn damage valid for mon_triffid volume");

        let mut too_burnt: Value = serde_json::to_value(&grown_snap).unwrap();
        too_burnt["lifecycle"]["zones"]["valley"]["changed"][slot.to_string()]["remains"]
            ["burnt"] = json!(750);
        let too_burnt: crate::WorldSnapshot = serde_json::from_value(too_burnt).unwrap();
        let err = start(Point { x: 0, y: 0 }, &spawns)
            .restore_snapshot(&too_burnt, |_| unreachable!())
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("invalid burn damage in a corpse"),
            "{err:#}"
        );
    }

    /// What: `grow_plants` leaves `t_tree_young` alone when a player, monster,
    /// or item occupies the square, preventing impassable `t_tree` overwrites
    /// that break snapshot restore. Why: Pass 2 `#319` P0-1. How: place
    /// `t_tree_young` under the player, a monster, an item, and on an empty
    /// square; run `grow_plants` until the tree-promotion roll fires; assert
    /// occupied squares stay `t_tree_young` while the empty one becomes `t_tree`
    /// and the snapshot restores cleanly.
    #[test]
    fn grow_plants_does_not_place_tree_on_occupied_tiles_and_restores() {
        let data = data();
        let make = || {
            let rows = vec!["......."; 7];
            let spec: MapSpec =
                serde_json::from_value(json!({"rows": rows, "fill_ter": "t_tree_young"})).unwrap();
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 3, y: 3 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_settlement(crate::Calendar::new(0, 12, 30).unwrap())
                .unwrap();
            w.spawn_monster(Point { x: 2, y: 3 }, "mon_zombie").unwrap();
            let rock = data.item_kind("rock").unwrap();
            w.place_ground_stack(Point { x: 4, y: 3 }, rock, 1).unwrap();
            w
        };
        let mut hit = None;
        for seed in 0..100_u64 {
            let mut w = make();
            let mut rolls = crate::random::Random(seed);
            w.grow_plants(Point { x: 3, y: 3 }, "mon_triffid", false, &mut rolls);
            if w.map
                .at(Point { x: 1, y: 1 })
                .is_some_and(|c| c.terrain.id == "t_tree")
            {
                hit = Some(w);
                break;
            }
        }
        let w = hit.expect("seed promoting empty t_tree_young to t_tree");
        assert_eq!(
            w.map.at(Point { x: 3, y: 3 }).unwrap().terrain.id,
            "t_tree_young"
        );
        assert_eq!(
            w.map.at(Point { x: 2, y: 3 }).unwrap().terrain.id,
            "t_tree_young"
        );
        assert_eq!(
            w.map.at(Point { x: 4, y: 3 }).unwrap().terrain.id,
            "t_tree_young"
        );
        let snap = w.snapshot().unwrap();
        make().restore_snapshot(&snap, |_| unreachable!()).unwrap();
    }
}
