//! BN `mon_spellcasting_actor::call`: casts supported monster spells within
//! range and sight, spending `casting_time` moves and routing damage spells
//! through survivor protection and `AttackReport`.

use super::{
    distance,
    named::{declared, AttackText, Handles, NamedAttack, Performed, Plan, Turn},
    swarm::ZONE_MONSTER_CAP,
    World,
};
use crate::{
    catalog::{AttackDeclaration, MonsterSpell},
    world::{
        combat::Target,
        gates,
        lifecycle::{BirthCause, Newborn, Side},
    },
    Catalog, DamageUnit, MonsterDefinition, Point, SpawnKind, Spell, SpellEffect,
};

pub(super) const SPELL: NamedAttack = NamedAttack {
    handles: Handles::Actor("spell"),
    wave: gates::COMBAT_MONSTER_SPELLS,
    name: AttackText::new("주문", "Spell"),
    accepts: accepts_spell,
    cooldown: declared,
    prepare: prepare_spell,
    perform: perform_spell,
    switches_off: false,
    memory: None,
};

/// A creature that a monster called with a spell and that stays.
pub(in crate::world) static SPELL_BROOD: BirthCause = BirthCause {
    name: "spell_brood",
    wave: gates::COMBAT_MONSTER_SPELLS,
    body_only: false,
    allows: |data, birth| {
        let maker = birth.maker.as_deref();
        birth.side == Side::Wild
            && maker
                .and_then(|id| data.monster_definition(id))
                .is_some_and(|def| {
                    def.tactics.declared.values().any(|attack| {
                        attack.actor.as_deref() == Some("spell")
                            && MonsterSpell::read(attack)
                                .ok()
                                .and_then(|decl| brood(data.spell(&decl.spell_id)?))
                                == Some(&birth.kind)
                    })
                })
    },
    shape: |_, _| {},
};

/// The species that a spell calls for good, always as an enemy.
fn brood(spell: &Spell) -> Option<&str> {
    let row = spell.row();
    let stays = ["HOSTILE_SUMMON", "PERMANENT"]
        .iter()
        .all(|flag| spell.flags.contains(*flag));
    (row["effect"] == "summon" && stays && row.get("extra_effects").is_none())
        .then(|| row["effect_str"].as_str())?
}

/// BN `monster_message` of the spells that call a [`brood`].
fn brood_line(spell: &str) -> Option<AttackText> {
    let (ko, en) = match spell {
        "stormbringer_electric_ball" => (
            "스톰브링거가 손짓하자 충전된 구름이 응축됩니다!",
            "Stormbringer beckons, and the charged cloud condenses!",
        ),
        "centipede_mom_summon" => (
            "작은 지네가 전투 와중에 튀어나옵니다!",
            "A small centipede is shaken off in the struggle!",
        ),
        "dermatik_emergence" => (
            "숙주가 갑자기 움직이자 더마틱 유충이 도망칩니다!",
            "The sudden motion of their host cause some dermatik larvae to flee!",
        ),
        "suspended_task_force_swarm" => (
            "탄피와 탄환으로 이뤄진 폭풍이 떨어져나와 당신에게 몰아칩니다!",
            "A swarm of casings and bullets breaks off from the swarm and flies towards you!",
        ),
        _ => return None,
    };
    Some(AttackText::new(ko, en))
}

/// The free squares around `center` that a called creature can stand on.
pub(super) fn call_sites(
    world: &World<'_>,
    center: Point,
    radius: u16,
    def: &MonsterDefinition,
) -> Vec<Point> {
    world
        .nearby_squares(center, radius)
        .filter(|&q| {
            world.distance_to(center, q) <= radius
                && world.free_square(q)
                && world.sees(center, q)
                && world.map.at(q).is_some_and(|c| def.allows_water_depth(c))
        })
        .collect()
}

/// How many creatures one cast calls.
pub(super) fn roll_count(world: &mut World<'_>, spell: &Spell, level: u8) -> u32 {
    let (lo, hi) = spell.power(level);
    let (lo, hi) = (lo.unsigned_abs(), hi.unsigned_abs());
    if hi > lo {
        lo + world.combat_state().rolls.below(u64::from(hi - lo) + 1) as u32
    } else {
        lo
    }
}

/// BN `spell_effect::spawn_summoned_monster`: each creature takes a random
/// free square of the area around the target.
fn call_brood(world: &mut World<'_>, caster: &str, center: Point, spell: &Spell, level: u8) {
    let data = world.map.catalog();
    let Some(def) = brood(spell).and_then(|id| data.monster_definition(id)) else {
        return;
    };
    let mut sites = call_sites(world, center, spell.radius(level), def);
    let mut left = roll_count(world, spell, level);
    while left > 0 && !sites.is_empty() && world.living_monsters() < ZONE_MONSTER_CAP {
        let pick = world.combat_state().rolls.below(sites.len() as u64) as usize;
        let young = Newborn {
            kind: &def.id,
            maker: Some(caster),
            side: Side::Wild,
            position: sites.swap_remove(pick),
        };
        if world.give_birth(&SPELL_BROOD, young).is_ok() {
            left -= 1;
        }
    }
}

fn accepts_spell(data: &Catalog, _: &MonsterDefinition, attack: &AttackDeclaration) -> bool {
    let Ok(decl) = MonsterSpell::read(attack) else {
        return false;
    };
    let Some(spell) = data.spell(&decl.spell_id) else {
        return false;
    };
    if let Some(id) = brood(spell) {
        return data.spawn_enabled(SpawnKind::Monster, id) && spell.power(decl.level).1 != 0;
    }
    // Keep spells with extra follow-up effects unsupported until monster
    // spellcasting executes follow-up chains.
    if spell
        .rules
        .as_ref()
        .is_some_and(|r| !r.followups.is_empty())
    {
        return false;
    }
    match spell.effect {
        Some(SpellEffect::Attack(_)) => spell.power(decl.level).1 > 0,
        Some(SpellEffect::Noise) => spell.power(decl.level).1 > 0,
        Some(SpellEffect::Teleport | SpellEffect::Blink) => true,
        _ => false,
    }
}

fn prepare_spell(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    if !world.in_wave(gates::COMBAT_MONSTER_SPELLS) {
        return None;
    }
    let foe = turn.foe?;
    let decl = MonsterSpell::read(turn.attack).ok()?;
    let spell = world.map.catalog().spell(&decl.spell_id)?;
    let idx = world.monster_index(turn.slot)?;
    let mon_pos = world.zombies[idx].position;
    if brood(spell).is_some() {
        // BN checks neither range nor sight and takes no moves for these.
        let square = if decl.hit_self {
            mon_pos
        } else {
            world.target_square(foe)?
        };
        return (world.living_monsters() < ZONE_MONSTER_CAP).then_some(Plan {
            cost: 0,
            target: Some(foe),
            square: Some(square),
        });
    }
    let cost = spell.casting_time(decl.level);
    match spell.effect? {
        SpellEffect::Attack(_) => {
            if foe != Target::Player {
                return None;
            }
            let max_dist = if decl.hit_self {
                spell.radius(decl.level)
            } else {
                spell.range(decl.level)
            };
            if distance(mon_pos, world.player) > max_dist || !world.sees(mon_pos, world.player) {
                return None;
            }
            Some(Plan {
                cost,
                target: Some(Target::Player),
                square: Some(if decl.hit_self { mon_pos } else { world.player }),
            })
        }
        SpellEffect::Noise => {
            let foe_pos = match foe {
                Target::Player => world.player,
                Target::Monster(slot) => world.zombies[world.monster_index(slot)?].position,
                Target::Resident(id) => world.npcs().find(|n| n.id == id)?.position,
                Target::Vehicle { id, .. } => world.vehicles().find(|v| v.id == id)?.origin,
            };
            let range = spell.range(decl.level);
            if (range > 0 && distance(mon_pos, foe_pos) > range) || !world.sees(mon_pos, foe_pos) {
                return None;
            }
            Some(Plan {
                cost,
                target: Some(foe),
                square: Some(mon_pos),
            })
        }
        SpellEffect::Teleport | SpellEffect::Blink => {
            let max_dist = spell.range(decl.level).max(spell.radius(decl.level)).max(1);
            let def = world.monster_index(turn.slot).and_then(|idx| {
                let m = &world.zombies[idx];
                m.definition.or_else(|| world.monster_definition(m.kind))
            });
            if teleport_targets(world, mon_pos, max_dist, def).is_empty() {
                return None;
            }
            Some(Plan {
                cost,
                target: None,
                square: Some(mon_pos),
            })
        }
        _ => None,
    }
}

fn perform_spell(world: &mut World<'_>, turn: &Turn<'_>, plan: &Plan) -> Performed {
    let Ok(decl) = MonsterSpell::read(turn.attack) else {
        return Performed::No;
    };
    let Some(spell) = world.map.catalog().spell(&decl.spell_id) else {
        return Performed::No;
    };
    let Some(idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let mon_pos = world.zombies[idx].position;
    let caster = world.zombies[idx].kind.id().to_owned();
    if brood(spell).is_some() {
        let Some(center) = plan.square else {
            return Performed::No;
        };
        call_brood(world, &caster, center, spell, decl.level);
        return match brood_line(&spell.id) {
            Some(line) if world.sees(world.player, center) => Performed::Saying(line),
            _ => Performed::Yes,
        };
    }
    match spell.effect {
        Some(SpellEffect::Attack(kind)) => {
            if plan.target != Some(Target::Player) {
                return Performed::No;
            }
            let (lo, hi) = spell.power(decl.level);
            let lo = lo.max(0);
            let hi = hi.max(lo);
            let rolled = if hi > lo {
                let span = (hi - lo) as u64 + 1;
                lo + world.combat_state().rolls.below(span) as i32
            } else {
                lo
            };
            let raw = rolled.clamp(0, i32::from(u16::MAX)) as u16;
            if raw == 0 {
                return Performed::No;
            }
            let unit = DamageUnit {
                kind,
                amount: raw,
                penetration: spell.penetration(decl.level),
            };
            world.monster_spell_hit_player(&caster, spell, unit);
            Performed::Yes
        }
        Some(SpellEffect::Noise) => {
            let (lo, hi) = spell.power(decl.level);
            let volume = lo.max(hi).clamp(0, i32::from(u8::MAX)) as u8;
            if volume > 0 {
                world.noise(mon_pos, volume, turn.now);
            }
            Performed::Yes
        }
        Some(SpellEffect::Teleport | SpellEffect::Blink) => {
            let max_dist = spell.range(decl.level).max(spell.radius(decl.level)).max(1);
            let def = world.monster_index(turn.slot).and_then(|idx| {
                let m = &world.zombies[idx];
                m.definition.or_else(|| world.monster_definition(m.kind))
            });
            let candidates = teleport_targets(world, mon_pos, max_dist, def);
            if candidates.is_empty() {
                return Performed::No;
            }
            let pick = world.combat_state().rolls.below(candidates.len() as u64) as usize;
            let dest = candidates[pick];
            if let Some(idx) = world.monster_index(turn.slot) {
                world.zombies[idx].position = dest;
                world.invalidate_visibility();
            }
            Performed::Yes
        }
        _ => Performed::No,
    }
}

/// Passable, unoccupied tiles within `max_dist` of `origin` that a teleporting
/// monster may land on, excluding the player, vehicles, monsters and residents.
fn teleport_targets(
    world: &World<'_>,
    origin: crate::Point,
    max_dist: u16,
    def: Option<&crate::MonsterDefinition>,
) -> Vec<crate::Point> {
    world
        .nearby_squares(origin, max_dist)
        .filter(|&p| p != origin && distance(origin, p) <= max_dist)
        .filter(|&p| {
            world.can_monster_stand(def, p)
                && p != world.player
                && world.npc_at(p).is_none()
                && !world.zombies.iter().any(|m| m.position == p)
        })
        .collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{
        world::tactics::named::{rule, AttackSupport},
        Calendar, MapSpec, Point, Survivor, Wave,
    };
    use serde_json::json;
    use std::{collections::BTreeSet, path::Path, sync::OnceLock};

    pub(in crate::world::tactics) fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    /// Checks: every `type: "spell"` declaration in BN parses id, `min_level`,
    /// `hit_self`, and `cooldown`, and the sets of supported and unsupported
    /// monster spells stay locked. Why: C06 requires parsing all four fields
    /// and locking the unsupported spell count and ids. How: iterate every
    /// `AttackDeclaration` with `actor == Some("spell")` in `data/json`.
    #[test]
    fn bn_spell_declarations_parse_and_lock_unsupported_set() {
        let cat = data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["............"],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(cat).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(cat)).unwrap();
        w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();

        let slaver = cat.monster_definition("mon_mi_go_slaver").unwrap();
        let beam = slaver
            .tactics
            .declared
            .values()
            .find(|a| a.actor.as_deref() == Some("spell"))
            .unwrap();
        let parsed = MonsterSpell::read(beam).unwrap();
        assert_eq!(parsed.spell_id, "mi-go_slaver_beam");
        assert_eq!(parsed.level, 3);
        assert!(!parsed.hit_self);
        assert_eq!(parsed.cooldown, 100);

        let foreman = cat.monster_definition("mon_zombie_foreman").unwrap();
        let summon = foreman
            .tactics
            .declared
            .values()
            .find(|a| a.actor.as_deref() == Some("spell"))
            .unwrap();
        let parsed = MonsterSpell::read(summon).unwrap();
        assert_eq!(parsed.spell_id, "zombie_foreman_summoning");
        assert!(parsed.hit_self);
        assert_eq!(parsed.cooldown, 30);

        let mut supported = BTreeSet::new();
        let mut unsupported = BTreeSet::new();
        for def in cat.monster_definitions() {
            for attack in def.tactics.declared.values() {
                if attack.actor.as_deref() != Some("spell") {
                    continue;
                }
                let decl = MonsterSpell::read(attack).unwrap();
                match rule(cat, def, attack) {
                    Some(_) => {
                        supported.insert(decl.spell_id);
                    }
                    None => {
                        unsupported.insert(decl.spell_id);
                    }
                }
            }
        }
        let calls = [
            "anomaly_clone",
            "centipede_mom_summon",
            "dermatik_emergence",
            "mi-go_slaver_beam",
            "signal_tree_emission",
            "spell_kraken_boss_summon",
            "spell_mothman_ninja_vanish",
            "stormbringer_electric_ball",
            "suspended_task_force_swarm",
            "zombie_foreman_summoning",
            "zombie_supply_sergeant_summoning",
        ];
        assert_eq!(supported, calls.map(str::to_owned).into());
        let expected_unsupported = BTreeSet::from([
            "conjoiner_heal".to_owned(),
            "deafening_howl".to_owned(),
            "feral_pa_boss_time_dilation".to_owned(),
            "fpf_boss_shockwave".to_owned(),
            "spell_ghost_in_the_machine_blink".to_owned(),
            "spell_ghost_in_the_machine_static_bolt".to_owned(),
            "spell_mutant_alpha".to_owned(),
            "spell_mutant_elfa".to_owned(),
            "spell_mutant_elfa_decoy".to_owned(),
            "spell_mutant_medical".to_owned(),
            "spell_mutant_medical_summon".to_owned(),
            "spell_radiant_triffid_boss_blind".to_owned(),
            "spell_shade_boss_summon".to_owned(),
            "summon_task_force".to_owned(),
        ]);
        assert_eq!(unsupported.len(), 14);
        assert_eq!(unsupported, expected_unsupported);

        let conjoiner_spell = cat
            .special_attacks()
            .find(|(m, a, _)| *m == "mon_zombie_conjoiner" && *a == "spell")
            .map(|(_, _, s)| s);
        assert_eq!(conjoiner_spell, Some(AttackSupport::Missing));
    }

    /// Checks: `teleport_targets` excludes squares occupied by a resident.
    /// Why: a teleporting monster must not land on top of an NPC. How: spawn a
    /// resident on `(2, 0)` beside the player `(1, 0)` and assert `(2, 0)` is
    /// excluded while empty `(3, 0)` stays available.
    #[test]
    fn teleport_targets_skip_residents() {
        let cat = data();
        let community = crate::community::CommunityCatalog::from_json(
            &json!([
                {"type":"npc_class","id":"bystander","name":"bystander","job_description":"test"},
                {"type":"faction","id":"test_faction","name":"test","likes_u":0,"respects_u":0,"trusts_u":0,"known_by_u":true,"size":10,"power":10,"food_supply":{"rations":0},"wealth":0,"currency":"USD"},
                {"type":"npc","id":"bystander","name_suffix":"bystander","class":"bystander","faction":"test_faction"}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(cat).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(cat)).unwrap();
        w.enable_community(&community).unwrap();
        let npc_tile = Point { x: 2, y: 0 };
        w.spawn_npc("bystander", npc_tile).unwrap();
        let targets = teleport_targets(&w, Point { x: 3, y: 0 }, 1, None);
        assert!(!targets.contains(&npc_tile), "{targets:?}");
        assert!(targets.contains(&Point { x: 4, y: 0 }), "{targets:?}");
    }

    /// What: `teleport_targets` excludes deep water for non-swimming monsters.
    /// Why: audit P0-13 — `restore_snapshot` rejects non-gait monsters standing
    /// in `DEEP_WATER`. How: place `t_water_dp` adjacent to a breathing land
    /// monster (`mon_wolf`) and assert it is excluded while `t_floor` stays
    /// allowed.
    #[test]
    fn teleport_targets_skip_deep_water() {
        let cat = data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".w.."],
            "fill_ter": "t_floor",
            "terrain": {".": "t_floor", "w": "t_water_dp"},
        }))
        .unwrap();
        let mut w = World::new(spec.build(cat).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(cat)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.spawn_monster(Point { x: 2, y: 0 }, "mon_wolf").unwrap();
        let def = w.zombies[0].definition;
        let targets = teleport_targets(&w, Point { x: 2, y: 0 }, 1, def);
        assert!(!targets.contains(&Point { x: 1, y: 0 }), "{targets:?}");
        assert!(targets.contains(&Point { x: 3, y: 0 }), "{targets:?}");
    }

    /// Checks: a stormbringer calls one electric ball near the survivor, with
    /// BN's line, and the ball survives a save. Why: BN calls it without a
    /// check of range and leaves it on the map for good. How: play the attack
    /// once, look at the newcomer, then restore the snapshot.
    #[test]
    fn a_stormbringer_calls_a_ball_that_stays() {
        let cat = data();
        let start = || {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": vec![".".repeat(24); 24], "fill_ter": "t_floor"
            }))
            .unwrap();
            let mut w = World::new(spec.build(cat).unwrap(), Point { x: 4, y: 4 }).unwrap();
            w.set_survivor(Survivor::new(cat)).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_settlement(Calendar::default()).unwrap();
            w.enable_lifecycle(42).unwrap();
            w.spawn_monster(Point { x: 20, y: 4 }, "mon_zombie_stormbringer")
                .unwrap();
            w
        };
        let mut w = start();
        let slot = w.zombies[0].slot();
        let def = cat.monster_definition("mon_zombie_stormbringer").unwrap();
        let turn = Turn {
            slot,
            now: w.elapsed_moves,
            foe: Some(Target::Player),
            attack: &def.tactics.declared["spell"],
        };
        let plan = (SPELL.prepare)(&w, &turn).unwrap();
        assert_eq!(plan.cost, 0);
        let done = (SPELL.perform)(&mut w, &turn, &plan);
        assert_eq!(
            done,
            Performed::Saying(brood_line("stormbringer_electric_ball").unwrap())
        );
        let balls: Vec<_> = w.zombies[1..].iter().collect();
        assert_eq!(balls.len(), 1);
        assert_eq!(balls[0].kind.id(), "mon_stormbringer_electric_ball");
        assert!(distance(balls[0].position, w.player) <= 8);
        let mut copy = start();
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| anyhow::bail!("no other zones"))
            .unwrap();
        let saved = |w: &World<'_>| serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert_eq!(saved(&copy), saved(&w));
        assert_eq!(copy.zombies.len(), 2);
    }
}
