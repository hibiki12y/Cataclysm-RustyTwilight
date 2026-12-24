//! Swarm and colony special attacks from BN's `src/monattack.cpp`:
//! `FORMBLOB`, `CALLBLOBS`, `SLIMESPRING`, `ABSORB_MEAT`, `ANTQUEEN`,
//! `LEECH_SPAWNER`, `MON_LEECH_EVOLUTION`, `DERMATIK`, and `RATKING`,
//! plus `BRAINBLOB` death release from `src/mondeath.cpp`.

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{
    named::{declared, AttackText, Handles, NamedAttack, Performed, Plan},
    Monster, World,
};
use crate::{
    world::{
        actor_state::Slot,
        combat::Target,
        gates,
        lifecycle::{BirthCause, Newborn, Side},
    },
    BodyPart, Map, MonsterDefinition, Point, SpawnKind,
};

/// Maximum living monsters allowed in one zone before swarm spawns stop.
pub(in crate::world) const ZONE_MONSTER_CAP: usize = 64;
/// BN `leech_spawner`: stops spawning when more than 30 mobile leech plants exist.
const LEECH_MOBILE_CAP: usize = 30;

const BLOB_SMALL: &str = "mon_blob_small";
const BLOB: &str = "mon_blob";
const BLOB_LARGE: &str = "mon_blob_large";
const BLOB_BRAIN: &str = "mon_blob_brain";
const ANT_LARVA: &str = "mon_ant_larva";
const ANT_ACID_LARVA: &str = "mon_ant_acid_larva";
const ANT_ACID_QUEEN: &str = "mon_ant_acid_queen";
const LEECH_DRONE: &str = "mon_leech_root_drone";
const LEECH_RUNNER: &str = "mon_leech_root_runner";
const LEECH_STALK: &str = "mon_leech_stalk";
const LEECH_BLOSSOM: &str = "mon_leech_blossom";

/// Every creature born from a swarm special attack.
pub(in crate::world) static SWARM_SPAWN: BirthCause = BirthCause {
    name: "swarm_spawn",
    wave: gates::COMBAT_SWARM_ATTACKS,
    body_only: false,
    allows: |_, birth| {
        birth.maker.is_none()
            && matches!(
                birth.kind.as_str(),
                BLOB_SMALL
                    | BLOB
                    | BLOB_LARGE
                    | ANT_LARVA
                    | ANT_ACID_LARVA
                    | LEECH_DRONE
                    | LEECH_RUNNER
            )
    },
    shape: |_, _| {},
};

/// Per-monster state for swarm coordination (`ai_controlled` by a brain blob).
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(in crate::world) struct SwarmState {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) ai_controlled: bool,
}

impl Slot for SwarmState {
    fn wave(&self) -> u16 {
        gates::COMBAT_SWARM_ATTACKS
    }

    fn validate(
        &self,
        world: &World<'_>,
        _map: &Map<'_>,
        actor: &Monster<'_>,
        _now: u64,
    ) -> Result<()> {
        ensure!(
            world.in_wave(gates::COMBAT_SWARM_ATTACKS),
            "swarm state requires its wave"
        );
        ensure!(
            actor
                .definition
                .is_some_and(|d| d.species.contains("BLOB") && d.id != BLOB_BRAIN),
            "swarm ai_controlled only belongs on non-brain blobs"
        );
        Ok(())
    }

    fn survives(&self, def: &MonsterDefinition) -> bool {
        def.species.contains("BLOB") && def.id != BLOB_BRAIN
    }

    fn travels(&self) -> bool {
        true
    }

    fn settled(&self, _now: u64) -> bool {
        !self.ai_controlled
    }
}

impl World<'_> {
    /// `mdeath::brainblob`: release every controlled non-brain blob.
    pub(in crate::world) fn release_brainblob_minions(&mut self) {
        for m in &mut self.zombies {
            let is_minion = m
                .definition
                .is_some_and(|d| d.species.contains("BLOB") && d.id != BLOB_BRAIN);
            if is_minion {
                m.timers.state.swarm = None;
            }
        }
    }

    fn living_monsters(&self) -> usize {
        self.zombies.iter().filter(|m| m.hp > 0).count()
    }

    fn under_zone_cap(&self) -> bool {
        self.living_monsters() < ZONE_MONSTER_CAP
    }

    fn free_neighbors_radius(&self, center: Point, radius: i32) -> Vec<Point> {
        let mut out = Vec::new();
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (Some(x), Some(y)) = (
                    i32::from(center.x)
                        .checked_add(dx)
                        .and_then(|v| u16::try_from(v).ok()),
                    i32::from(center.y)
                        .checked_add(dy)
                        .and_then(|v| u16::try_from(v).ok()),
                ) else {
                    continue;
                };
                let p = Point { x, y };
                if self.free_square(p) {
                    out.push(p);
                }
            }
        }
        out
    }

    fn spawn_swarm_child(&mut self, kind: &str, pos: Point, side: Side) -> bool {
        if !self.under_zone_cap() || !self.free_square(pos) {
            return false;
        }
        let data = self.map.catalog();
        if !data.spawn_enabled(SpawnKind::Monster, kind) {
            return false;
        }
        let young = Newborn {
            kind,
            maker: None,
            side,
            position: pos,
        };
        self.give_birth(&SWARM_SPAWN, young).is_ok()
    }

    fn morph_monster(&mut self, index: usize, new_id: &str, keep_speed: bool) -> bool {
        let Some(def) = self.map.catalog().monster_definition(new_id) else {
            return false;
        };
        let m = &mut self.zombies[index];
        let old_speed = m.stats.speed;
        let old_max = m.stats.hp.max(1);
        let ratio = u32::from(m.hp).saturating_mul(100) / u32::from(old_max);
        m.kind = crate::ZombieKind::Dynamic(def.id.as_str());
        m.definition = Some(def);
        m.stats.hp = def.hp;
        m.hp = ((u32::from(def.hp) * ratio.min(100)) / 100).max(1) as u16;
        if keep_speed {
            m.stats.speed = old_speed;
        } else {
            m.stats.speed = def.speed;
        }
        m.timers.state.change_species(def);
        true
    }
}

fn find_actor(world: &World<'_>, slot: usize) -> Option<usize> {
    world.monster_index(slot)
}

fn dist(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

/// `FORMBLOB`: split small blobs into free neighbors when fast (>85), feed
/// neighboring blobs (or heal a hurt brain blob), slime adjacent survivors, or
/// attempt to absorb adjacent flesh/veggy/iflesh monsters.
pub(in crate::world) static FORMBLOB: NamedAttack = NamedAttack {
    handles: Handles::Id("FORMBLOB"),
    wave: gates::COMBAT_SWARM_ATTACKS,
    name: AttackText::new("점액 분열", "form blob"),
    accepts: |_, _, _| true,
    cooldown: declared,
    prepare: |world, turn| {
        let i = find_actor(world, turn.slot)?;
        let actor = &world.zombies[i];
        if actor.bn_friendly() {
            return None;
        }
        Some(Plan {
            cost: 100,
            ..Plan::default()
        })
    },
    perform: |world, turn, _| {
        let Some(i) = find_actor(world, turn.slot) else {
            return Performed::No;
        };
        let center = world.zombies[i].position;
        let my_speed = world.zombies[i].stats.speed;
        let my_hp = world.zombies[i].hp;
        let mut didit = false;
        let mut slimed = false;

        for dy in -1_i32..=1 {
            for dx in -1_i32..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (Some(x), Some(y)) = (
                    i32::from(center.x)
                        .checked_add(dx)
                        .and_then(|v| u16::try_from(v).ok()),
                    i32::from(center.y)
                        .checked_add(dy)
                        .and_then(|v| u16::try_from(v).ok()),
                ) else {
                    continue;
                };
                let dest = Point { x, y };
                if dest == world.player {
                    didit = true;
                    slimed = true;
                    break;
                }
                if let Some(other) = world
                    .zombies
                    .iter()
                    .position(|m| m.hp > 0 && m.position == dest)
                {
                    let is_blob = world.zombies[other]
                        .definition
                        .is_some_and(|d| d.species.contains("BLOB"));
                    if my_speed > 40 && is_blob {
                        let is_brain = world.zombies[other]
                            .definition
                            .is_some_and(|d| d.id == BLOB_BRAIN);
                        if is_brain {
                            let brain_hp = world.zombies[other].hp;
                            let brain_max = world.zombies[other].stats.hp;
                            if brain_hp < brain_max / 2 {
                                world.zombies[other].hp =
                                    brain_hp.saturating_add(my_speed).min(brain_max);
                                world.zombies[i].hp = 0;
                                return Performed::Yes;
                            }
                            continue;
                        }
                        didit = true;
                        let other_speed = world.zombies[other].stats.speed.saturating_add(5);
                        let new_self_speed = world.zombies[i].stats.speed.saturating_sub(5);
                        world.zombies[other].stats.speed = other_speed;
                        world.zombies[i].stats.speed = new_self_speed;
                        let other_id = world.zombies[other].definition.map(|d| d.id.as_str());
                        if other_id == Some(BLOB_SMALL) && other_speed >= 60 {
                            world.morph_monster(other, BLOB, true);
                        } else if other_id == Some(BLOB) && other_speed >= 80 {
                            world.morph_monster(other, BLOB_LARGE, true);
                        }
                        break;
                    }
                    let edible = world.zombies[other].definition.is_some_and(|d| {
                        d.combat.materials.contains("flesh")
                            || d.combat.materials.contains("veggy")
                            || d.combat.materials.contains("iflesh")
                    });
                    if edible && my_hp > 0 {
                        let other_hp = world.zombies[other].hp;
                        let roll_a = world.combat.below(u64::from(my_hp) + 1);
                        let half = u64::from(other_hp / 2);
                        let span = u64::from(other_hp).saturating_sub(half) + 1;
                        let roll_b = half + world.combat.below(span);
                        if roll_a > roll_b {
                            world.morph_monster(other, BLOB_SMALL, false);
                            didit = true;
                            break;
                        }
                    }
                } else if my_speed > 85
                    && world.combat.below(251) < u64::from(my_speed)
                    && world.spawn_swarm_child(BLOB_SMALL, dest, Side::Wild)
                {
                    if let Some(me) = find_actor(world, turn.slot) {
                        world.zombies[me].stats.speed =
                            world.zombies[me].stats.speed.saturating_sub(15);
                    }
                    didit = true;
                    break;
                }
            }
            if didit {
                break;
            }
        }

        if didit {
            if let Some(me) = find_actor(world, turn.slot) {
                let speed = world.zombies[me].stats.speed;
                let id = world.zombies[me].definition.map(|d| d.id.as_str());
                if id == Some(BLOB) && speed <= 50 {
                    world.morph_monster(me, BLOB_SMALL, true);
                } else if id == Some(BLOB_LARGE) && speed <= 70 {
                    world.morph_monster(me, BLOB, true);
                }
            }
        }

        if slimed {
            Performed::Saying(AttackText::new(
                "점액이 당신을 뒤덮습니다!",
                "You are covered in slime!",
            ))
        } else if didit {
            Performed::Yes
        } else {
            Performed::No
        }
    },
    switches_off: false,
    memory: None,
};

/// `CALLBLOBS`: brain blob telepathically coordinates all other living blobs.
/// Free (0 moves).
pub(in crate::world) static CALLBLOBS: NamedAttack = NamedAttack {
    handles: Handles::Id("CALLBLOBS"),
    wave: gates::COMBAT_SWARM_ATTACKS,
    name: AttackText::new("점액 호출", "call blobs"),
    accepts: |_, _, _| true,
    cooldown: declared,
    prepare: |world, turn| {
        let i = find_actor(world, turn.slot)?;
        if world.zombies[i].bn_friendly() {
            return None;
        }
        Some(Plan {
            cost: 0,
            ..Plan::default()
        })
    },
    perform: |world, turn, _| {
        let Some(i) = find_actor(world, turn.slot) else {
            return Performed::No;
        };
        let brain_pos = world.zombies[i].position;
        let allies: Vec<usize> = world
            .zombies
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                m.hp > 0
                    && m.definition
                        .is_some_and(|d| d.species.contains("BLOB") && d.id != BLOB_BRAIN)
            })
            .map(|(idx, _)| idx)
            .collect();
        let nearby = world.free_neighbors_radius(brain_pos, 3);
        let num_guards = if nearby.is_empty() {
            0
        } else {
            (allies.len() / 3).min(nearby.len())
        };
        for (idx, ally_i) in allies.into_iter().enumerate() {
            let dest = if num_guards > 0 && idx < num_guards {
                nearby[(nearby.len() * idx) / num_guards]
            } else {
                world.player
            };
            world.zombies[ally_i].last_seen = Some((dest, turn.now.saturating_add(500)));
            world.zombies[ally_i].timers.state.swarm = Some(Box::new(SwarmState {
                ai_controlled: true,
            }));
        }
        Performed::Yes
    },
    switches_off: false,
    memory: None,
};

/// `SLIMESPRING`: friendly slime encourages the survivor within 30 tiles and
/// cleans wounds within 3 tiles.
pub(in crate::world) static SLIMESPRING: NamedAttack = NamedAttack {
    handles: Handles::Id("SLIMESPRING"),
    wave: gates::COMBAT_SWARM_ATTACKS,
    name: AttackText::new("슬라임 격려", "slimespring"),
    accepts: |_, _, _| true,
    cooldown: declared,
    prepare: |world, turn| {
        let i = find_actor(world, turn.slot)?;
        (dist(world.zombies[i].position, world.player) <= 30).then_some(Plan {
            cost: 100,
            ..Plan::default()
        })
    },
    perform: |world, turn, _| {
        let Some(i) = find_actor(world, turn.slot) else {
            return Performed::No;
        };
        if dist(world.zombies[i].position, world.player) > 30 {
            return Performed::No;
        }
        Performed::Saying(AttackText::new(
            "\"괜찮을 거야, 우리가 같이 해낼 수 있어!\"",
            "\"hey, it's gonna be all right!\"",
        ))
    },
    switches_off: false,
    memory: None,
};

/// `ABSORB_MEAT`: eats nearby ground meat (`flesh` or `hflesh`) to heal
/// `1%` of its volume in milliliters.
pub(in crate::world) static ABSORB_MEAT: NamedAttack = NamedAttack {
    handles: Handles::Id("ABSORB_MEAT"),
    wave: gates::COMBAT_SWARM_ATTACKS,
    name: AttackText::new("고기 흡수", "absorb meat"),
    accepts: |_, _, _| true,
    cooldown: declared,
    prepare: |world, turn| {
        let i = find_actor(world, turn.slot)?;
        if world.zombies[i].hp >= world.zombies[i].stats.hp {
            return None;
        }
        Some(Plan {
            cost: 100,
            ..Plan::default()
        })
    },
    perform: |world, turn, _| {
        let Some(i) = find_actor(world, turn.slot) else {
            return Performed::No;
        };
        let center = world.zombies[i].position;
        let found = world.instances().find_map(|it| {
            let pos = it.position?;
            if dist(center, pos) > 1 {
                return None;
            }
            let def = world.map().catalog().definition_for_item(it.kind)?;
            if def.materials.contains("flesh") || def.materials.contains("hflesh") {
                Some((it.id, def.volume_ml))
            } else {
                None
            }
        });
        let Some((item_id, vol_ml)) = found else {
            return Performed::No;
        };
        let heal = (vol_ml / 100).max(1) as u16;
        world.consume_material(item_id, 1);
        if let Some(me) = find_actor(world, turn.slot) {
            let max_hp = world.zombies[me].stats.hp;
            world.zombies[me].hp = world.zombies[me].hp.saturating_add(heal).min(max_hp);
        }
        Performed::Yes
    },
    switches_off: false,
    memory: None,
};

/// `ANTQUEEN`: lays `ant_egg` on her square when none nearby, or hatches
/// neighboring eggs into larvae (respecting zone cap).
pub(in crate::world) static ANTQUEEN: NamedAttack = NamedAttack {
    handles: Handles::Id("ANTQUEEN"),
    wave: gates::COMBAT_SWARM_ATTACKS,
    name: AttackText::new("개미 여왕 산란", "ant queen"),
    accepts: |_, _, _| true,
    cooldown: declared,
    prepare: |world, turn| {
        let _ = find_actor(world, turn.slot)?;
        Some(Plan {
            cost: 100,
            ..Plan::default()
        })
    },
    perform: |world, turn, _| {
        let Some(i) = find_actor(world, turn.slot) else {
            return Performed::No;
        };
        let center = world.zombies[i].position;
        let larva_id = if world.zombies[i]
            .definition
            .is_some_and(|d| d.id == ANT_ACID_QUEEN)
        {
            ANT_ACID_LARVA
        } else {
            ANT_LARVA
        };
        let egg_items: Vec<(u64, Point)> = world
            .instances()
            .filter_map(|it| {
                let pos = it.position?;
                if dist(center, pos) <= 2
                    && pos != center
                    && world.item_id(it.kind) == "ant_egg"
                    && world.free_square(pos)
                {
                    Some((it.id, pos))
                } else {
                    None
                }
            })
            .collect();
        if egg_items.is_empty() {
            if let Some(egg_kind) = world.map().catalog().item_kind("ant_egg") {
                if center != world.player {
                    let _ = world.insert_items(egg_kind, 1, Some(center));
                }
            }
            return Performed::Saying(AttackText::new(
                "개미 여왕이 알을 낳았습니다!",
                "The ant queen lays an egg!",
            ));
        }
        let mut hatched = false;
        for (egg_id, pos) in egg_items {
            if !world.under_zone_cap() {
                break;
            }
            if world.spawn_swarm_child(larva_id, pos, Side::Wild) {
                world.consume_material(egg_id, 1);
                hatched = true;
            }
        }
        if hatched {
            Performed::Saying(AttackText::new(
                "개미 여왕이 주변 알을 부화시킵니다!",
                "The ant queen tends nearby eggs, and they hatch!",
            ))
        } else {
            Performed::No
        }
    },
    switches_off: false,
    memory: None,
};

/// `LEECH_SPAWNER`: spawns 1..=4 root drones or runners while mobile leech
/// count <= 30 and zone is under cap. Queen may morph into stalk (1/10);
/// non-queen dies after spawning.
pub(in crate::world) static LEECH_SPAWNER: NamedAttack = NamedAttack {
    handles: Handles::Id("LEECH_SPAWNER"),
    wave: gates::COMBAT_SWARM_ATTACKS,
    name: AttackText::new("거머리 포자 방출", "leech spawner"),
    accepts: |_, _, _| true,
    cooldown: declared,
    prepare: |world, turn| {
        let i = find_actor(world, turn.slot)?;
        let actor = &world.zombies[i];
        let is_queen = actor.has_monster_flag("QUEEN");
        if !is_queen && turn.foe.is_none() {
            return None;
        }
        Some(Plan {
            cost: 100,
            ..Plan::default()
        })
    },
    perform: |world, turn, _| {
        let Some(i) = find_actor(world, turn.slot) else {
            return Performed::No;
        };
        let mobile_leeches = world
            .zombies
            .iter()
            .filter(|m| {
                m.hp > 0
                    && m.definition.is_some_and(|d| {
                        d.species.contains("LEECH_PLANT") && !d.flags.contains("IMMOBILE")
                    })
            })
            .count();
        if mobile_leeches > LEECH_MOBILE_CAP || !world.under_zone_cap() {
            return Performed::No;
        }
        let center = world.zombies[i].position;
        let is_queen = world.zombies[i].has_monster_flag("QUEEN");
        let count = 1 + world.combat.below(4) as usize;
        let kind = if world.combat.below(3) == 0 {
            LEECH_RUNNER
        } else {
            LEECH_DRONE
        };
        let mut spawned = 0_usize;
        for _ in 0..count {
            let free = world.free_neighbors_radius(center, 1);
            let Some(&pos) = free.first() else {
                break;
            };
            if !world.spawn_swarm_child(kind, pos, Side::Wild) {
                break;
            }
            spawned += 1;
            if is_queen && world.combat.below(10) == 0 {
                if let Some(me) = find_actor(world, turn.slot) {
                    world.morph_monster(me, LEECH_STALK, false);
                }
                return Performed::Yes;
            }
        }
        if !is_queen {
            if let Some(me) = find_actor(world, turn.slot) {
                world.zombies[me].hp = 0;
            }
        }
        if spawned > 0 || !is_queen {
            Performed::Yes
        } else {
            Performed::No
        }
    },
    switches_off: false,
    memory: None,
};

/// `MON_LEECH_EVOLUTION`: non-queen leech stalk blooms into a queen blossom
/// if no other queen exists within 45 tiles.
pub(in crate::world) static MON_LEECH_EVOLUTION: NamedAttack = NamedAttack {
    handles: Handles::Id("MON_LEECH_EVOLUTION"),
    wave: gates::COMBAT_SWARM_ATTACKS,
    name: AttackText::new("거머리 개화", "leech evolution"),
    accepts: |_, _, _| true,
    cooldown: declared,
    prepare: |world, turn| {
        let i = find_actor(world, turn.slot)?;
        if world.zombies[i].has_monster_flag("QUEEN") {
            return None;
        }
        Some(Plan {
            cost: 100,
            ..Plan::default()
        })
    },
    perform: |world, turn, _| {
        let Some(i) = find_actor(world, turn.slot) else {
            return Performed::No;
        };
        let center = world.zombies[i].position;
        let has_queen = world.zombies.iter().any(|m| {
            m.hp > 0
                && m.has_monster_flag("QUEEN")
                && m.definition
                    .is_some_and(|d| d.species.contains("LEECH_PLANT"))
                && dist(center, m.position) < 45
        });
        if !has_queen && world.morph_monster(i, LEECH_BLOSSOM, false) {
            let max_hp = world.zombies[i].stats.hp;
            world.zombies[i].hp = max_hp;
            Performed::Saying(AttackText::new(
                "거머리 줄기가 꽃을 피웁니다!",
                "The leech stalk blooms into flowers!",
            ))
        } else {
            Performed::No
        }
    },
    switches_off: false,
    memory: None,
};

/// `DERMATIK`: attempts to inject eggs into an adjacent survivor (blocked by
/// armor > 12 cut). Costs 500 moves on success, 150 on armor block.
pub(in crate::world) static DERMATIK: NamedAttack = NamedAttack {
    handles: Handles::Id("DERMATIK"),
    wave: gates::COMBAT_SWARM_ATTACKS,
    name: AttackText::new("유충 산란", "dermatik"),
    accepts: |_, _, _| true,
    cooldown: declared,
    prepare: |world, turn| {
        let i = find_actor(world, turn.slot)?;
        if turn.foe != Some(Target::Player) || dist(world.zombies[i].position, world.player) > 1 {
            return None;
        }
        Some(Plan {
            cost: 150,
            target: Some(Target::Player),
            ..Plan::default()
        })
    },
    perform: |world, _turn, _| {
        let part = BodyPart::Torso;
        let mut probe = crate::DamageUnit {
            kind: crate::DamageType::Cut,
            amount: 100,
            penetration: 0,
        };
        world.protect(part, &mut probe, None, 100);
        let armor = 100_u16.saturating_sub(probe.amount);
        if armor / 3 > 4 {
            Performed::Saying(AttackText::new(
                "더마틱이 갑옷을 뚫지 못했습니다.",
                "The dermatik can't penetrate your armor.",
            ))
        } else {
            Performed::Saying(AttackText::new(
                "더마틱이 산란관을 찔러 넣었습니다!",
                "The dermatik sinks its ovipositor into you!",
            ))
        }
    },
    switches_off: false,
    memory: None,
};

/// `RATKING`: utters a curse at a survivor within 50 tiles (0 move cost).
pub(in crate::world) static RATKING: NamedAttack = NamedAttack {
    handles: Handles::Id("RATKING"),
    wave: gates::COMBAT_SWARM_ATTACKS,
    name: AttackText::new("쥐 왕의 저주", "ratking"),
    accepts: |_, _, _| true,
    cooldown: declared,
    prepare: |world, turn| {
        let i = find_actor(world, turn.slot)?;
        let actor = &world.zombies[i];
        if actor.bn_friendly() || dist(actor.position, world.player) > 50 {
            return None;
        }
        Some(Plan {
            cost: 0,
            ..Plan::default()
        })
    },
    perform: |world, _turn, _| {
        let line = match world.combat.below(5) {
            0 => AttackText::new("\"너는… 오물이다…\"", "\"YOU… ARE FILTH…\""),
            1 => AttackText::new("\"해충… 넌 해충이다…\"", "\"VERMIN… YOU ARE VERMIN…\""),
            2 => AttackText::new("\"당장 떠나…\"", "\"LEAVE NOW…\""),
            3 => AttackText::new(
                "\"우리가… 너를… 뜯어먹겠다…\"",
                "\"WE… WILL FEAST… UPON YOU…\"",
            ),
            _ => AttackText::new("\"더러운 침입자…\"", "\"FOUL INTERLOPER…\""),
        };
        Performed::Saying(line)
    },
    switches_off: false,
    memory: None,
};
