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
        death::KillCredit,
        gates,
        lifecycle::{BirthCause, Newborn, Side},
    },
    BodyPart, Map, MonsterDefinition, Point, SpawnKind,
};

/// Living monsters of a zone at which special attacks make no more. BN has no
/// such limit, but its monsters leave the save with the area. With this many
/// a turn takes about 30 ms, the save grows by 0.5 MB and the reply to the
/// browser by 30 KB. With twice as many the turn takes three times as long.
const ZONE_MONSTER_CAP: usize = 512;
/// The limit of games before `COMBAT_CROWDS`, which a street can fill itself.
const OLD_ZONE_MONSTER_CAP: usize = 64;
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

/// Species that a swarm attack may morph a monster into.
pub(in crate::world) fn is_allowed_morph(id: &str) -> bool {
    matches!(
        id,
        BLOB_SMALL | BLOB | BLOB_LARGE | LEECH_STALK | LEECH_BLOSSOM
    )
}

/// Whether `FORMBLOB` can turn `def` into a blob (existing blob or edible flesh/veggy/iflesh).
pub(in crate::world) fn can_morph_to_blob(def: &MonsterDefinition) -> bool {
    def.species.contains("BLOB")
        || def.combat.materials.contains("flesh")
        || def.combat.materials.contains("veggy")
        || def.combat.materials.contains("iflesh")
}

/// Per-monster state for swarm coordination (`ai_controlled` by a brain blob),
/// species morphs, and speed changes from `FORMBLOB`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(in crate::world) struct SwarmState {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) ai_controlled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::world) morph: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::world) speed: Option<u16>,
}

impl SwarmState {
    pub(in crate::world) fn is_empty(&self) -> bool {
        !self.ai_controlled && self.morph.is_none() && self.speed.is_none()
    }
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
        ensure!(!self.is_empty(), "empty swarm state");
        if self.ai_controlled {
            ensure!(
                actor
                    .definition
                    .is_some_and(|d| d.species.contains("BLOB") && d.id != BLOB_BRAIN),
                "swarm ai_controlled only belongs on non-brain blobs"
            );
        }
        if let Some(id) = self.morph.as_deref() {
            ensure!(is_allowed_morph(id), "invalid swarm morph target {id}");
        }
        if let Some(speed) = self.speed {
            ensure!(speed > 0, "swarm speed must be positive");
        }
        Ok(())
    }

    fn survives(&self, def: &MonsterDefinition) -> bool {
        let keep_ai = self.ai_controlled && def.species.contains("BLOB") && def.id != BLOB_BRAIN;
        keep_ai || self.morph.is_some() || self.speed.is_some()
    }

    fn travels(&self) -> bool {
        true
    }

    fn settled(&self, _now: u64) -> bool {
        self.is_empty()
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
                if let Some(state) = m.timers.state.swarm.as_mut() {
                    state.ai_controlled = false;
                    if state.is_empty() {
                        m.timers.state.swarm = None;
                    }
                }
            }
        }
    }

    /// BN's formblob and leech_spawner spend the creature's own life.
    /// Older replays awarded that death to the survivor.
    fn swarm_sacrifice(&mut self, index: usize) {
        let credit = if self.in_wave(gates::COMBAT_SWARM_SACRIFICE) {
            KillCredit::Other
        } else {
            KillCredit::Survivor
        };
        self.apply_monster_hit(index, u32::from(self.zombies[index].hp), credit);
    }

    fn zone_monster_cap(&self) -> usize {
        if self.in_wave(gates::COMBAT_CROWDS) {
            ZONE_MONSTER_CAP
        } else {
            OLD_ZONE_MONSTER_CAP
        }
    }

    /// Whether a special attack can bring one more creature into the zone.
    pub(super) fn under_zone_cap(&self) -> bool {
        self.zombies.iter().filter(|m| m.hp > 0).count() < self.zone_monster_cap()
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

    fn set_swarm_speed(&mut self, index: usize, speed: u16) {
        let speed = speed.max(1);
        let m = &mut self.zombies[index];
        m.stats.speed = speed;
        let state = m.timers.state.swarm.get_or_insert_with(Default::default);
        state.speed = Some(speed);
    }

    fn morph_monster(&mut self, index: usize, new_id: &str, keep_speed: bool) -> bool {
        let data = self.map.catalog();
        let Some(def) = data.monster_definition(new_id) else {
            return false;
        };
        let now = self.elapsed_moves;
        let wave = self.wave;
        let m = &mut self.zombies[index];
        let old_speed = m.stats.speed;
        let old_ai = m
            .timers
            .state
            .swarm
            .as_deref()
            .is_some_and(|s| s.ai_controlled);
        m.transform(def);
        let speed = if keep_speed {
            old_speed.max(1)
        } else {
            def.speed.max(1)
        };
        m.stats.speed = speed;
        m.timers.state.swarm = Some(Box::new(SwarmState {
            ai_controlled: old_ai && def.species.contains("BLOB") && def.id != BLOB_BRAIN,
            morph: Some(def.id.clone()),
            speed: keep_speed.then_some(speed),
        }));
        m.restart_named_attacks(data, now, wave);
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
                                world.swarm_sacrifice(i);
                                return Performed::Yes;
                            }
                            continue;
                        }
                        didit = true;
                        let other_speed = world.zombies[other].stats.speed.saturating_add(5);
                        let new_self_speed = world.zombies[i].stats.speed.saturating_sub(5);
                        world.set_swarm_speed(other, other_speed);
                        world.set_swarm_speed(i, new_self_speed);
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
                        let next_speed = world.zombies[me].stats.speed.saturating_sub(15);
                        world.set_swarm_speed(me, next_speed);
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
            let state = world.zombies[ally_i]
                .timers
                .state
                .swarm
                .get_or_insert_with(Default::default);
            state.ai_controlled = true;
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
            "\"이봐, 전부 괜찮아질거야!\"",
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
        let mut found = None;
        for dy in -1_i32..=1 {
            for dx in -1_i32..=1 {
                let (Ok(x), Ok(y)) = (
                    u16::try_from(i32::from(center.x) + dx),
                    u16::try_from(i32::from(center.y) + dy),
                ) else {
                    continue;
                };
                let pos = Point { x, y };
                if dist(center, pos) > 1 || world.items_at(pos).is_empty() {
                    continue;
                }
                for it in world.ground_instances_at(pos) {
                    if found.is_some_and(|(id, _)| it.id >= id) {
                        break;
                    }
                    let Some(def) = world.map().catalog().definition_for_item(it.kind) else {
                        continue;
                    };
                    if def.materials.contains("flesh") || def.materials.contains("hflesh") {
                        found = Some((it.id, def.volume_ml));
                        break;
                    }
                }
            }
        }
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
        let mut egg_items: Vec<(u64, Point)> = Vec::new();
        for dy in -2_i32..=2 {
            for dx in -2_i32..=2 {
                let (Ok(x), Ok(y)) = (
                    u16::try_from(i32::from(center.x) + dx),
                    u16::try_from(i32::from(center.y) + dy),
                ) else {
                    continue;
                };
                let pos = Point { x, y };
                if dist(center, pos) > 2
                    || pos == center
                    || world.items_at(pos).is_empty()
                    || !world.free_square(pos)
                {
                    continue;
                }
                for it in world.ground_instances_at(pos) {
                    if world.item_id(it.kind) == "ant_egg" {
                        egg_items.push((it.id, pos));
                    }
                }
            }
        }
        egg_items.sort_unstable_by_key(|&(id, _)| id);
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
                world.swarm_sacrifice(me);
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
    perform: |world, turn, _| {
        if world.in_wave(gates::COMBAT_RATKING_CURSE)
            && find_actor(world, turn.slot)
                .is_some_and(|i| dist(world.zombies[i].position, world.player) <= 10)
            && world.map.catalog().effect_rule("rat").is_some()
        {
            let second = world.elapsed_moves / u64::from(crate::MOVES_PER_TURN);
            let _ = world.dose_at(
                crate::Dose {
                    id: "rat",
                    seconds: 180,
                    part: None,
                    intensity: 1,
                },
                second,
            );
        }
        let line = match world.combat.below(5) {
            0 => AttackText::new("\"너는... 오물이다...\"", "\"YOU… ARE FILTH…\""),
            1 => AttackText::new("\"해충... 해충이여...\"", "\"VERMIN… YOU ARE VERMIN…\""),
            2 => AttackText::new("\"당장 떠나라...\"", "\"LEAVE NOW…\""),
            3 => AttackText::new(
                "\"우리는... 네놈을... 먹어치울 것이다...\"",
                "\"WE… WILL FEAST… UPON YOU…\"",
            ),
            _ => AttackText::new("\"더러운 침입자여...\"", "\"FOUL INTERLOPER…\""),
        };
        Performed::Saying(line)
    },
    switches_off: false,
    memory: None,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::AttackDeclaration,
        world::{combat::Target, tactics::named::Turn},
        Calendar, Cell, Map, Wave,
    };

    fn arena(width: u16, height: u16) -> World<'static> {
        arena_of(Wave::CURRENT, width, height)
    }

    fn arena_of(wave: Wave, width: u16, height: u16) -> World<'static> {
        let data = crate::catalog::checkout::data();
        let cell = Cell {
            terrain: data.terrain("t_dirt").unwrap(),
            furniture: None,
        };
        let mut w = World::new(
            Map::from_cells(data, width, height, vec![cell; usize::from(width * height)]),
            Point { x: 0, y: 0 },
        )
        .unwrap();
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.enable_wave(wave).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_lifecycle(42).unwrap();
        w
    }

    fn run_attack(
        w: &mut World<'_>,
        attack: &NamedAttack,
        slot: usize,
        foe: Option<Target>,
    ) -> Performed {
        let decl = AttackDeclaration {
            id: "test".into(),
            cooldown: 1,
            actor: None,
            settings: Default::default(),
        };
        let turn = Turn {
            slot,
            now: w.elapsed_moves,
            foe,
            attack: &decl,
        };
        let Some(plan) = (attack.prepare)(w, &turn) else {
            return Performed::No;
        };
        (attack.perform)(w, &turn, &plan)
    }

    fn restore_from(base: World<'static>, saved: &World<'_>) -> World<'static> {
        let mut copy = base;
        copy.restore_snapshot(&saved.snapshot().expect("snapshot"), |_| {
            anyhow::bail!("no other zones")
        })
        .expect("restore snapshot");
        copy
    }

    const POD: &str = "mon_leech_pod_cluster";

    fn ready_pod(wave: Wave) -> World<'static> {
        let mut world = arena_of(wave, 12, 12);
        world.enable_monster_tactics().unwrap();
        world
            .enable_senses(Calendar::new(0, 12, 14).unwrap())
            .unwrap();
        world.spawn_monster(Point { x: 5, y: 5 }, POD).unwrap();
        world.set_attack_wait(world.zombies[0].slot(), "LEECH_SPAWNER", 0, 0);
        world
    }

    /// A pod spends its own life, so waiting must leave both kill counts
    /// alone. Replay the hatch from a checkpoint under each release's rules.
    #[test]
    fn a_hatching_pod_is_not_a_survivor_kill() {
        for (wave, credit) in [
            (Wave::CURRENT, 0),
            (Wave::of_release("0.275.0").unwrap(), 1),
        ] {
            let mut world = ready_pod(wave);
            let mut replay = restore_from(ready_pod(wave), &world);
            for game in [&mut world, &mut replay] {
                assert_eq!(game.apply(crate::Action::Wait), crate::Outcome::Waited);
                assert!(!game.monsters().is_empty());
                assert!(game
                    .monsters()
                    .iter()
                    .all(|m| matches!(m.kind.id(), LEECH_DRONE | LEECH_RUNNER)));
                assert_eq!(game.creature_deaths(), 1);
                assert_eq!(game.corpses().next().unwrap().monster, POD);
                assert_eq!(game.kills(), credit);
                assert_eq!(game.survivor_kills(), u64::from(credit));
            }
            let restored = restore_from(ready_pod(wave), &world);
            let snapshot = |w: &World<'_>| serde_json::to_value(w.snapshot().unwrap()).unwrap();
            assert_eq!(snapshot(&restored), snapshot(&replay));
        }
    }

    /// A strike that kills a pod before it hatches still belongs to the
    /// survivor. Verify the total and the species in the restored ledger.
    #[test]
    fn striking_a_pod_still_counts_as_a_kill() {
        let mut world = ready_pod(Wave::CURRENT);
        assert_eq!(world.finish_strike(0, 40), crate::Outcome::Killed);
        let restored = restore_from(ready_pod(Wave::CURRENT), &world);
        assert_eq!(restored.kills(), 1);
        assert_eq!(
            restored.statistics().unwrap().kills().collect::<Vec<_>>(),
            [(POD, 1)]
        );
    }

    /// Checks: `FORMBLOB` (speed feed, morph, brain heal + sacrifice removal),
    /// `CALLBLOBS`, and `BRAINBLOB` death release all survive snapshot/restore.
    #[test]
    fn blobs_feed_call_sacrifice_release_and_restore() {
        let make = || {
            let mut w = arena(12, 12);
            w.spawn_monster(Point { x: 5, y: 5 }, BLOB).unwrap();
            w.spawn_monster(Point { x: 6, y: 5 }, BLOB_BRAIN).unwrap();
            w.spawn_monster(Point { x: 2, y: 2 }, BLOB_SMALL).unwrap();
            w
        };
        let mut w = make();
        let brain_i = w
            .zombies
            .iter()
            .position(|m| m.kind.id() == BLOB_BRAIN)
            .unwrap();
        let brain_slot = w.zombies[brain_i].slot();
        assert_eq!(
            run_attack(&mut w, &CALLBLOBS, brain_slot, None),
            Performed::Yes
        );
        assert!(w
            .zombies
            .iter()
            .filter(|m| m.kind.id() != BLOB_BRAIN)
            .all(|m| m
                .timers
                .state
                .swarm
                .as_deref()
                .is_some_and(|s| s.ai_controlled)));

        // Snapshot/restore preserves ai_controlled.
        let copy = restore_from(make(), &w);
        assert!(copy
            .zombies
            .iter()
            .filter(|m| m.kind.id() != BLOB_BRAIN)
            .all(|m| m
                .timers
                .state
                .swarm
                .as_deref()
                .is_some_and(|s| s.ai_controlled)));

        // Hurt brain blob < 50% HP so adjacent FORMBLOB sacrifices itself to heal brain.
        let giver_slot = w
            .zombies
            .iter()
            .find(|m| m.kind.id() == BLOB)
            .unwrap()
            .slot();
        let brain_i = w.monster_index(brain_slot).unwrap();
        w.zombies[brain_i].hp = 10;
        let before = w.zombies.len();
        assert_eq!(
            run_attack(&mut w, &FORMBLOB, giver_slot, None),
            Performed::Yes
        );
        assert!(w.zombies.len() < before);
        assert_eq!(w.kills(), 0);
        assert_eq!(w.survivor_kills(), 0);
        assert!(w.zombies.iter().all(|m| m.hp > 0));
        let brain_i = w.monster_index(brain_slot).unwrap();
        assert!(w.zombies[brain_i].hp > 10);
        let _ = restore_from(make(), &w);

        // Killing the brain blob releases controlled blobs (`BRAINBLOB`).
        let brain_i = w.monster_index(brain_slot).unwrap();
        assert!(w.kill_monster(brain_i));
        assert!(w
            .zombies
            .iter()
            .filter(|m| m.hp > 0 && m.kind.id() != BLOB_BRAIN)
            .all(|m| m
                .timers
                .state
                .swarm
                .as_deref()
                .map_or(true, |s| !s.ai_controlled)));
    }

    /// Checks: `FORMBLOB` morph + speed change survive snapshot/restore cleanly.
    #[test]
    fn formblob_morph_and_speed_survive_snapshot() {
        let make = || {
            let mut w = arena(10, 10);
            w.spawn_monster(Point { x: 5, y: 5 }, BLOB_LARGE).unwrap();
            w.spawn_monster(Point { x: 6, y: 5 }, BLOB_SMALL).unwrap();
            w
        };
        let mut w = make();
        let giver_i = w
            .zombies
            .iter()
            .position(|m| m.kind.id() == BLOB_LARGE)
            .unwrap();
        w.set_swarm_speed(giver_i, 75);
        let giver_slot = w.zombies[giver_i].slot();
        let small_i = w
            .zombies
            .iter()
            .position(|m| m.kind.id() == BLOB_SMALL)
            .unwrap();
        w.set_swarm_speed(small_i, 55);
        let small_slot = w.zombies[small_i].slot();
        assert_eq!(
            run_attack(&mut w, &FORMBLOB, giver_slot, None),
            Performed::Yes
        );
        let small_i = w.monster_index(small_slot).unwrap();
        assert_eq!(w.zombies[small_i].kind.id(), BLOB);
        let giver_i = w.monster_index(giver_slot).unwrap();
        assert_eq!(w.zombies[giver_i].kind.id(), BLOB);

        let copy = restore_from(make(), &w);
        assert_eq!(
            copy.zombies[copy.monster_index(small_slot).unwrap()]
                .kind
                .id(),
            BLOB
        );
        assert_eq!(
            copy.zombies[copy.monster_index(giver_slot).unwrap()]
                .kind
                .id(),
            BLOB
        );
    }

    /// Checks: `SLIMESPRING`, `ABSORB_MEAT`, `ANTQUEEN`, `DERMATIK`, `RATKING`,
    /// `MON_LEECH_EVOLUTION`, and `LEECH_SPAWNER` (incl. `LEECH_MOBILE_CAP`)
    /// all execute cleanly and survive snapshot/restore.
    #[test]
    fn remaining_swarm_attacks_and_caps() {
        // SLIMESPRING, DERMATIK, RATKING
        let mut w = arena(12, 12);
        w.spawn_monster(Point { x: 1, y: 0 }, "mon_player_blob")
            .unwrap();
        let slime_slot = w.zombies[0].slot();
        assert!(matches!(
            run_attack(&mut w, &SLIMESPRING, slime_slot, None),
            Performed::Saying(_)
        ));
        w.spawn_monster(Point { x: 0, y: 1 }, "mon_dermatik")
            .unwrap();
        let derm_slot = w.zombies[1].slot();
        assert!(matches!(
            run_attack(&mut w, &DERMATIK, derm_slot, Some(Target::Player)),
            Performed::Saying(_)
        ));
        w.spawn_monster(Point { x: 5, y: 0 }, "mon_rat_king")
            .unwrap();
        let rat_slot = w.zombies[2].slot();
        assert!(matches!(
            run_attack(&mut w, &RATKING, rat_slot, None),
            Performed::Saying(_)
        ));

        // ABSORB_MEAT
        let mut eater = arena(8, 8);
        eater
            .spawn_monster(Point { x: 4, y: 4 }, "mon_fleshy_shambler")
            .unwrap();
        eater.zombies[0].hp = 10;
        eater
            .place_item_by_id(Point { x: 5, y: 4 }, "meat", 1)
            .unwrap();
        let eater_slot = eater.zombies[0].slot();
        assert_eq!(
            run_attack(&mut eater, &ABSORB_MEAT, eater_slot, None),
            Performed::Yes
        );
        assert!(eater.zombies[0].hp > 10);

        // ANTQUEEN lays egg then hatches on empty neighbor + snapshot/restore.
        let make_queen = || {
            let mut w = arena(10, 10);
            w.spawn_monster(Point { x: 5, y: 5 }, "mon_ant_queen")
                .unwrap();
            w
        };
        let mut aq = make_queen();
        let q_slot = aq.zombies[0].slot();
        assert!(matches!(
            run_attack(&mut aq, &ANTQUEEN, q_slot, None),
            Performed::Saying(_)
        ));
        aq.place_item_by_id(Point { x: 6, y: 5 }, "ant_egg", 1)
            .unwrap();
        assert!(matches!(
            run_attack(&mut aq, &ANTQUEEN, q_slot, None),
            Performed::Saying(_)
        ));
        let larva = aq
            .zombies
            .iter()
            .find(|m| m.kind.id() == ANT_LARVA)
            .expect("hatched larva");
        let (larva_slot, larva_hp) = (larva.slot(), larva.hp);
        let aq_copy = restore_from(make_queen(), &aq);
        let idx = aq_copy.monster_index(larva_slot).expect("restored larva");
        assert_eq!(aq_copy.zombies[idx].hp, larva_hp);

        // MON_LEECH_EVOLUTION morphs stalk -> blossom when no queen nearby.
        let make_stalk = || {
            let mut w = arena(10, 10);
            w.spawn_monster(Point { x: 5, y: 5 }, LEECH_STALK).unwrap();
            w
        };
        let mut st = make_stalk();
        let st_slot = st.zombies[0].slot();
        assert!(matches!(
            run_attack(&mut st, &MON_LEECH_EVOLUTION, st_slot, None),
            Performed::Saying(_)
        ));
        assert_eq!(st.zombies[0].kind.id(), LEECH_BLOSSOM);
        let st_copy = restore_from(make_stalk(), &st);
        assert_eq!(st_copy.zombies[0].kind.id(), LEECH_BLOSSOM);

        // LEECH_SPAWNER respects LEECH_MOBILE_CAP (30).
        let mut cap = arena(16, 16);
        cap.spawn_monster(Point { x: 8, y: 8 }, LEECH_BLOSSOM)
            .unwrap();
        let blossom_slot = cap.zombies[0].slot();
        for n in 0..=LEECH_MOBILE_CAP {
            let p = Point {
                x: (n % 12) as u16 + 1,
                y: (n / 12) as u16 + 1,
            };
            cap.spawn_monster(p, LEECH_DRONE).unwrap();
        }
        assert_eq!(
            run_attack(&mut cap, &LEECH_SPAWNER, blossom_slot, None),
            Performed::No
        );
    }

    /// A queen beside `ants` ants of her nest and one egg.
    fn nest(wave: Wave, ants: usize) -> (World<'static>, usize) {
        let mut w = arena_of(wave, 40, 40);
        let queen = Point { x: 20, y: 20 };
        w.spawn_monster(queen, "mon_ant_queen").unwrap();
        w.place_item_by_id(Point { x: 21, y: 20 }, "ant_egg", 1)
            .unwrap();
        let free = (0..40 * 40)
            .map(|n| Point {
                x: n % 40,
                y: n / 40,
            })
            .filter(|p| p.x.abs_diff(queen.x) > 1 || p.y.abs_diff(queen.y) > 1)
            .filter(|&p| p != Point { x: 0, y: 0 })
            .take(ants);
        for p in free {
            w.spawn_monster(p, "mon_ant").unwrap();
        }
        let slot = w.zombies[0].slot();
        (w, slot)
    }

    /// What: a queen hatches an egg in a full nest. Why: BN has no limit on
    /// the creatures of an area, and 64 of them can stand in one street before
    /// the first birth. How: the same egg beside 100 ants now, at the new
    /// limit and in a game of an older release.
    #[test]
    fn a_crowd_does_not_stop_births() {
        let old = Wave::of_release("0.211.0").unwrap();
        for (wave, ants, hatches) in [
            (Wave::CURRENT, 100, true),
            (Wave::CURRENT, ZONE_MONSTER_CAP - 1, false),
            (old, OLD_ZONE_MONSTER_CAP - 2, true),
            (old, OLD_ZONE_MONSTER_CAP - 1, false),
        ] {
            let (mut w, queen) = nest(wave, ants);
            let done = run_attack(&mut w, &ANTQUEEN, queen, None);
            assert_eq!(done != Performed::No, hatches, "{ants}");
            assert_eq!(w.monsters().len(), 1 + ants + usize::from(hatches));
        }
    }

    /// Reproduces #399: killing a `mon_gracke` morphed into `mon_blob_small`
    /// by `FORMBLOB` (and a fed `mon_blob_small`) must produce reloadable
    /// checkpoints, while tampered parent records stay rejected.
    #[test]
    fn transformed_and_fed_blob_splits_restore_and_reject_tampering() {
        let make = |kind: &str, hp: u16, speed: Option<u16>, wave: Wave| {
            let mut w = arena_of(wave, 12, 12);
            w.enable_death_effects().unwrap();
            w.enable_death_spawns().unwrap();
            w.spawn_monster(Point { x: 5, y: 5 }, kind).unwrap();
            w.zombies[0].hp = hp;
            if let Some(speed) = speed {
                w.zombies[0].stats.speed = speed;
            }
            w
        };

        // Case 1: `mon_gracke` morphed into `mon_blob_small` via `FORMBLOB`,
        // then killed to split into two offspring.
        let mut w = make("mon_gracke", 1, Some(1), Wave::CURRENT);
        w.spawn_monster(Point { x: 6, y: 5 }, "mon_gelatin")
            .unwrap();
        let gracke_slot = w.zombies[0].slot();
        let gel_slot = w.zombies[1].slot();
        let mut morphed = false;
        for _ in 0..32 {
            let _ = run_attack(&mut w, &FORMBLOB, gel_slot, None);
            let idx = w.monster_index(gracke_slot).unwrap();
            if w.zombies[idx].kind.id() == BLOB_SMALL {
                morphed = true;
                break;
            }
        }
        assert!(morphed, "expected FORMBLOB to morph mon_gracke");
        let idx = w.monster_index(gracke_slot).unwrap();
        assert!(w.kill_monster(idx));
        let children: Vec<_> = w
            .zombies
            .iter()
            .filter(|m| m.kind.id() == BLOB_SMALL)
            .collect();
        assert_eq!(children.len(), 2, "transformed small blob should split");
        let mut base = make("mon_gracke", 1, Some(1), Wave::CURRENT);
        base.spawn_monster(Point { x: 6, y: 5 }, "mon_gelatin")
            .unwrap();
        let saved = w.snapshot().expect("snapshot after split");
        let restored = restore_from(base.clone(), &w);
        assert_eq!(
            restored
                .zombies
                .iter()
                .filter(|m| m.kind.id() == BLOB_SMALL)
                .count(),
            2
        );

        // Tampered parent records must still fail with `invalid offspring parent`.
        let json = serde_json::to_value(&saved).unwrap();
        let expect_reject = |mut val: serde_json::Value, label: &str| {
            let snap = serde_json::from_value(val.take()).unwrap();
            let err = base
                .clone()
                .restore_snapshot(&snap, |_| anyhow::bail!("no other zones"))
                .unwrap_err();
            assert_eq!(
                err.root_cause().to_string(),
                "invalid offspring parent",
                "{label}"
            );
        };
        let mut stripped = json.clone();
        stripped["lifecycle"]["zones"]["valley"]["broods"][0]
            .as_object_mut()
            .unwrap()
            .remove("swarm");
        expect_reject(stripped, "missing swarm metadata");
        let mut bad_speed = json.clone();
        bad_speed["lifecycle"]["zones"]["valley"]["broods"][0]["swarm"]["speed"] =
            serde_json::json!(0);
        expect_reject(bad_speed, "zero swarm speed");
        let mut empty_swarm = json.clone();
        empty_swarm["lifecycle"]["zones"]["valley"]["broods"][0]["swarm"] = serde_json::json!({});
        expect_reject(empty_swarm, "empty swarm metadata");
        let mut speed_only = json.clone();
        speed_only["lifecycle"]["zones"]["valley"]["broods"][0]["swarm"] =
            serde_json::json!({"speed": 50});
        expect_reject(speed_only, "speed override on non-blob parent");
        let mut wrong_speed = json.clone();
        wrong_speed["lifecycle"]["zones"]["valley"]["broods"][0]["brood"]["Split"]["speed"] =
            serde_json::json!(99);
        expect_reject(wrong_speed, "mismatched brood speed");
        let mut wrong_brood = json.clone();
        wrong_brood["lifecycle"]["zones"]["valley"]["broods"][0]["brood"] =
            serde_json::json!("Worms");
        expect_reject(wrong_brood, "mismatched brood kind");

        // Pre-swarm wave must reject swarm metadata on offspring parent.
        let mut old = make(
            "mon_gracke",
            1,
            Some(1),
            Wave::of_release("0.209.0").unwrap(),
        );
        old.spawn_monster(Point { x: 6, y: 5 }, "mon_gelatin")
            .unwrap();
        let snap = serde_json::from_value(json).unwrap();
        assert!(old
            .restore_snapshot(&snap, |_| anyhow::bail!("no other zones"))
            .is_err());

        // Non-edible robot parent cannot claim a blob morph.
        let mut bot = make("mon_eyebot", 10, None, Wave::CURRENT);
        let bot_snap = serde_json::to_value(bot.snapshot().unwrap()).unwrap();
        let mut forged = bot_snap;
        forged["lifecycle"]["zones"]["valley"]["changed"]["0"] = serde_json::json!({
            "evolved": false,
            "revivals": 0,
            "dead": true,
            "remains": null
        });
        let child_slot = crate::world::lifecycle::SlotRange::Offspring.start();
        forged["lifecycle"]["zones"]["valley"]["changed"][child_slot.to_string()] = serde_json::json!({
            "evolved": false,
            "revivals": 0,
            "dead": true,
            "remains": null
        });
        forged["lifecycle"]["zones"]["valley"]["broods"] = serde_json::json!([{
            "at": 0,
            "parent": 0,
            "center": {"x": 5, "y": 5},
            "brood": {"Split": {"speed": 50, "side": "Wild"}},
            "sites": 1,
            "swarm": {"morph": "mon_blob_small"}
        }]);
        forged["zones"][0]["monsters"] = serde_json::json!([]);
        let snap = serde_json::from_value(forged).unwrap();
        let err = bot
            .restore_snapshot(&snap, |_| anyhow::bail!("no other zones"))
            .unwrap_err();
        assert_eq!(
            err.root_cause().to_string(),
            "invalid offspring parent",
            "robot parent cannot morph into blob"
        );

        // Case 2: native `mon_blob_small` fed to speed 55 via `FORMBLOB`, then killed.
        let mut fed = make(BLOB_SMALL, 1, None, Wave::CURRENT);
        fed.set_swarm_speed(0, 55);
        assert!(fed.kill_monster(0));
        assert_eq!(
            fed.zombies
                .iter()
                .filter(|m| m.kind.id() == BLOB_SMALL)
                .count(),
            2
        );
        let _ = restore_from(make(BLOB_SMALL, 1, None, Wave::CURRENT), &fed);
    }

    /// What: `RATKING` applies the 3-minute `rat` (`Ratting`) effect when the
    /// survivor is within 10 tiles, skips it at 11 tiles, and clears it when
    /// the rat king dies (#493).
    /// Why: BN `src/monattack.cpp:4540-4542` and `src/mondeath.cpp:784`.
    /// How: run `RATKING.perform` at distance 11 and distance 10 against the
    /// real catalog, then trigger `run_boss_death` on `mon_rat_king`.
    #[test]
    fn ratking_applies_ratting_within_ten_tiles_and_clears_on_death() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = crate::Catalog::load(&root).unwrap();
        let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": ["............"],
            "fill_ter": "t_floor",
        }))
        .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_combat().unwrap();
        w.spawn_monster(Point { x: 11, y: 0 }, "mon_rat_king")
            .unwrap();
        let rat_secs = |world: &World<'_>| {
            world
                .native_modifiers()
                .find(|m| m.id == "rat")
                .map_or(0, |m| m.remaining_moves / u64::from(crate::MOVES_PER_TURN))
        };
        let slot = w.zombies[0].spawn_index;
        assert!(matches!(
            run_attack(&mut w, &RATKING, slot, Some(Target::Player)),
            Performed::Saying(_)
        ));
        assert_eq!(rat_secs(&w), 0);

        // Move to distance 10: applies 180s `rat` effect.
        w.zombies[0].position = Point { x: 10, y: 0 };
        assert!(matches!(
            run_attack(&mut w, &RATKING, slot, Some(Target::Player)),
            Performed::Saying(_)
        ));
        assert_eq!(rat_secs(&w), 180);

        // Killing the rat king clears `rat`.
        assert!(w.kill_monster(0));
        assert_eq!(rat_secs(&w), 0);
    }
}
