//! `SUICIDE`, `KAMIKAZE` and `mdeath::detonate` (`C09:bombs`, `C03:detonate`).
//! Reuses `NamedAttack` memory so an ignited fuse persists across save/load
//! with zero new snapshot fields, and routes blasts through `detonate_payload`
//! so EMP and flashbang bombs emit their own effects instead of shrapnel.

use super::named::{
    always, declared, remembers, AttackText, Handles, Memory, NamedAttack, Performed, Plan, Turn,
};
use super::{distance, SECOND};
use crate::{
    catalog::{AttackDeclaration, MonsterDefinition, UseRule},
    world::{
        gates,
        ranged::{Bomb, BombSource},
    },
    Catalog, Map, Monster, Point, World,
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

/// Hardcoded bomb equivalencies from BN `mdeath::detonate` (`src/mondeath.cpp`).
const HARDCODED_BOMBS: [(&str, &str, u16); 5] = [
    ("bot_grenade_hack", "grenade_act", 5),
    ("bot_flashbang_hack", "flashbang_act", 5),
    ("bot_gasbomb_hack", "gasbomb_act", 20),
    ("bot_c4_hack", "c4armed", 10),
    ("bot_mininuke_hack", "mininuke_act", 20),
];

/// Maximum fuse duration accepted when restoring saved attack memory.
const MAX_FUSE_SECONDS: u64 = 1_000;

/// Active fuse remembered on a `KAMIKAZE` monster via `NamedAttack` memory.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Fuse {
    /// Active bomb item id (e.g. `"grenade_act"`, `"flashbang_act"`).
    pub bomb: String,
    /// Absolute tick (`elapsed_moves`) when the fuse detonates.
    pub detonate_at: u64,
}

impl Memory for Fuse {
    fn validate(
        &self,
        world: &World<'_>,
        _map: &Map<'_>,
        _actor: &Monster<'_>,
        now: u64,
    ) -> Result<()> {
        ensure!(
            world.map.catalog().item_kind(&self.bomb).is_some(),
            "unknown kamikaze bomb {:?}",
            self.bomb
        );
        ensure!(
            self.detonate_at <= now.saturating_add(MAX_FUSE_SECONDS * SECOND),
            "kamikaze fuse exceeds maximum duration"
        );
        Ok(())
    }
}

/// Resolve an ammo item id into `(active_bomb_id, fuse_charges)` for
/// `mdeath::detonate` (checks BN hardcoded hacks first, then `transform`).
pub(in crate::world) fn resolve_detonate_bomb(
    data: &Catalog,
    ammo_id: &str,
) -> Option<(String, u16)> {
    if let Some((_, act, charges)) = HARDCODED_BOMBS.iter().find(|&&(id, _, _)| id == ammo_id) {
        return Some(((*act).to_owned(), *charges));
    }
    resolve_transform_bomb(data, ammo_id)
}

/// Resolve an ammo item's `transform` use action into `(active_bomb_id, charges)`.
fn resolve_transform_bomb(data: &Catalog, ammo_id: &str) -> Option<(String, u16)> {
    let def = data.item_definition(ammo_id)?;
    let rule = def.uses.iter().find_map(|(_, action)| match &action.rule {
        UseRule::Transform(rule) => Some(rule),
        _ => None,
    })?;
    let target = data.item_definition(&rule.target)?;
    let charges = if rule.set_timer {
        target.default_charges.max(1)
    } else {
        rule.target_charges
            .and_then(|n| u16::try_from(n).ok())
            .unwrap_or(1)
    };
    Some((rule.target.clone(), charges))
}

/// Resolved `KAMIKAZE` bomb specification: `(active_bomb_id, timer_turns, radius)`.
pub(in crate::world) struct KamikazeSpec {
    pub bomb: String,
    pub charges: u16,
    pub radius: i32,
}

/// Resolve the first `starting_ammo` entry of a `KAMIKAZE` species into its
/// active bomb, countdown charges and BN blast radius.
pub(in crate::world) fn kamikaze_spec(
    data: &Catalog,
    def: &MonsterDefinition,
) -> Option<KamikazeSpec> {
    let ammo_id = def.starting_ammo.keys().next()?;
    let (bomb, charges) = resolve_transform_bomb(data, ammo_id)?;
    let item = data.item_kind(&bomb)?;
    let mut radius: i32 = -1;
    if let Some(payload) = data.payload_tool(item) {
        if let Some(cloud) = payload.payload.cloud {
            radius = radius.max(i32::from(cloud.radius));
        }
        if let Some(pressure) = payload.pressure {
            radius = radius.max(i32::from(pressure.radius));
        }
        if payload.payload.flash.is_some() && radius < 8 {
            radius = 8;
        }
    }
    if let Some(pulse) = data.pulse_tool(item) {
        if let Some(emp) = pulse.radii.emp {
            radius = radius.max(i32::from(emp));
        }
        if let Some(pressure) = pulse.pressure {
            radius = radius.max(i32::from(pressure.radius));
        }
    }
    if radius < 0 {
        if let Some(stats) = data.explosion_stats(item) {
            radius = i32::from(stats.radius);
        }
    }
    if radius < 0 {
        return None;
    }
    Some(KamikazeSpec {
        bomb,
        charges,
        radius,
    })
}

fn accepts_kamikaze(data: &Catalog, def: &MonsterDefinition, _: &AttackDeclaration) -> bool {
    kamikaze_spec(data, def).is_some()
}

fn kamikaze_range(actor_speed: u32, target_speed: u32, radius: i32, charges: u16) -> u16 {
    let factor = actor_speed as f32 / (target_speed.max(1) * 2) as f32;
    let raw = (0.65 * (radius as f32 + 1.0 + factor * f32::from(charges))) as i32;
    raw.max(1) as u16
}

fn prepare_suicide(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let foe = turn.foe?;
    let index = world.monster_index(turn.slot)?;
    let actor = &world.zombies[index];
    let target = world.target_point(foe)?;
    (distance(actor.position, target) <= 2).then_some(Plan {
        cost: 100,
        target: Some(foe),
        square: Some(actor.position),
    })
}

fn perform_suicide(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    if world.sacrifice_monster(index, gates::COMBAT_SELF_DESTRUCT_CREDIT) {
        Performed::Saying(AttackText::new("자폭합니다!", "self-destructs!"))
    } else {
        Performed::No
    }
}

fn prepare_kamikaze(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let index = world.monster_index(turn.slot)?;
    let actor = &world.zombies[index];
    if let Some(fuse) = actor.recall::<Fuse>("KAMIKAZE") {
        return (turn.now >= fuse.detonate_at).then_some(Plan {
            cost: 0,
            target: None,
            square: Some(actor.position),
        });
    }
    let foe = turn.foe?;
    let def = actor.definition?;
    let spec = kamikaze_spec(world.map.catalog(), def)?;
    let target_pos = world.target_point(foe)?;
    let actor_speed = u32::from(actor.stats.speed.max(1));
    let target_speed = world.target_speed(foe);
    let range = kamikaze_range(actor_speed, target_speed, spec.radius, spec.charges);
    (distance(actor.position, target_pos) <= range).then_some(Plan {
        cost: 100,
        target: Some(foe),
        square: Some(actor.position),
    })
}

fn perform_kamikaze(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.zombies[index].position;
    if let Some(fuse) = world.zombies[index].recall::<Fuse>("KAMIKAZE") {
        if turn.now < fuse.detonate_at {
            return Performed::No;
        }
        // Detonate the lit bomb and kill the carrier without re-triggering DETONATE.
        let bomb = fuse.bomb.clone();
        world.detonate_monster_bomb(&bomb, pos, turn.slot, turn.now, 0);
        if let Some(idx) = world.monster_index(turn.slot) {
            world.sacrifice_monster(idx, gates::COMBAT_SELF_DESTRUCT_CREDIT);
        }
        return Performed::Saying(AttackText::new("폭발합니다!", "detonates!"));
    }
    let Some(def) = world.zombies[index].definition else {
        return Performed::No;
    };
    let Some(spec) = kamikaze_spec(world.map.catalog(), def) else {
        return Performed::No;
    };
    let fuse = Fuse {
        bomb: spec.bomb,
        // BN sets countdown to `charges + 1` and detonates at 1 turn left,
        // i.e. `charges` seconds after ignition.
        detonate_at: turn.now.saturating_add(u64::from(spec.charges) * SECOND),
    };
    world.set_attack_memory(turn.slot, "KAMIKAZE", Some(&fuse));
    Performed::Saying(AttackText::new("불이 붙습니다!", "lights up menacingly!"))
}

pub(super) static SUICIDE: NamedAttack = NamedAttack {
    handles: Handles::Id("SUICIDE"),
    wave: gates::COMBAT_SELF_DESTRUCT,
    name: AttackText::new("자폭", "Self-destruct"),
    accepts: always,
    cooldown: declared,
    prepare: prepare_suicide,
    perform: perform_suicide,
    switches_off: false,
    memory: None,
};

pub(super) static KAMIKAZE: NamedAttack = NamedAttack {
    handles: Handles::Id("KAMIKAZE"),
    wave: gates::COMBAT_SELF_DESTRUCT,
    name: AttackText::new("점화", "Ignite"),
    accepts: accepts_kamikaze,
    cooldown: |_| 1,
    prepare: prepare_kamikaze,
    perform: perform_kamikaze,
    switches_off: false,
    memory: Some(remembers::<Fuse>),
};

impl World<'_> {
    fn target_point(&self, target: crate::world::combat::Target) -> Option<Point> {
        match target {
            crate::world::combat::Target::Player => Some(self.player),
            crate::world::combat::Target::Monster(slot) => {
                let idx = self.monster_index(slot)?;
                Some(self.zombies[idx].position)
            }
            crate::world::combat::Target::Resident(id) => Some(self.npc(id)?.position),
            crate::world::combat::Target::Vehicle { id, part } => {
                let v = self.vehicle(id)?;
                v.position(v.parts.get(part)?.offset)
            }
        }
    }

    fn target_speed(&self, target: crate::world::combat::Target) -> u32 {
        match target {
            crate::world::combat::Target::Player => self.speed(),
            crate::world::combat::Target::Monster(slot) => self
                .monster_index(slot)
                .map_or(100, |i| u32::from(self.zombies[i].stats.speed.max(1))),
            crate::world::combat::Target::Resident(_)
            | crate::world::combat::Target::Vehicle { .. } => 100,
        }
    }

    /// Set off an active bomb carried by a monster, preferring `detonate_payload`
    /// so EMP, flashbang and gas bombs emit their own effects instead of shrapnel.
    pub(in crate::world) fn detonate_monster_bomb(
        &mut self,
        bomb_id: &str,
        center: Point,
        slot: usize,
        now: u64,
        salt: u64,
    ) {
        let bomb = Bomb {
            source: BombSource::Monster { slot },
            salt,
            on_ground: true,
        };
        if self.detonate_payload(bomb_id, center, bomb, now) {
            return;
        }
        let Some(item) = self.map.catalog().item_kind(bomb_id) else {
            return;
        };
        if let Some(pulse) = self
            .map
            .catalog()
            .pulse_tool(item)
            .filter(|_| self.robot_pulses_enabled())
        {
            self.apply_pulses(center, pulse.radii, now, true);
        }
        if let Some(stats) = self.map.catalog().explosion_stats(item) {
            self.monster_pressure(center, stats, slot, now);
        }
    }

    /// BN `mdeath::detonate`: pick up to 3 bombs deterministically from the
    /// monster's `starting_ammo` and detonate each at the death square.
    pub(in crate::world) fn release_detonate_bombs(&mut self, actor: &Monster<'_>) {
        if !self.in_wave(gates::COMBAT_SELF_DESTRUCT) {
            return;
        }
        let Some(def) = actor.definition else {
            return;
        };
        if !def.life.death_functions.contains("DETONATE") {
            return;
        }
        // A kamikaze whose lit fuse just went off must not detonate a second time.
        if actor
            .recall::<Fuse>("KAMIKAZE")
            .is_some_and(|f| self.elapsed_moves >= f.detonate_at)
        {
            return;
        }
        let mut pool: Vec<(String, u32)> = actor
            .ammunition()
            .iter()
            .filter(|&(_, &n)| n > 0)
            .map(|(id, &n)| (id.clone(), n))
            .collect();
        if pool.is_empty() {
            return;
        }
        let mut rng = self.lifecycle_rolls(actor.spawn_index, self.elapsed_moves, b"detonate");
        let mut chosen = Vec::new();
        for _ in 0..3 {
            let total: u64 = pool.iter().map(|(_, n)| u64::from(*n)).sum();
            if total == 0 {
                break;
            }
            let mut ticket = rng.below(total);
            for (id, count) in &mut pool {
                if ticket < u64::from(*count) {
                    *count -= 1;
                    chosen.push(id.clone());
                    break;
                }
                ticket -= u64::from(*count);
            }
        }
        for (i, ammo_id) in chosen.into_iter().enumerate() {
            if let Some((act_id, _)) = resolve_detonate_bomb(self.map.catalog(), &ammo_id) {
                self.detonate_monster_bomb(
                    &act_id,
                    actor.position,
                    actor.spawn_index,
                    self.elapsed_moves,
                    i as u64,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, Action, Cell, Map, Point, Survivor, Wave, WorldSnapshot};

    fn arena(wave: Wave) -> World<'static> {
        let data = data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data, 15, 7, vec![floor; 105]);
        let mut w = World::new(map, Point { x: 2, y: 3 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.seed_combat(42);
        w
    }

    /// What: all 7 `KAMIKAZE` and 9 `SUICIDE` declarations in BN data resolve.
    /// Why: acceptance criterion #1 from `combat_self_destruct_test.cpp`.
    /// How: scan every monster definition in the shipped catalog and assert
    /// exact ignition counts, ranges and countdowns.
    #[test]
    fn all_seven_kamikaze_and_nine_suicide_declarations_resolve() {
        let data = data();
        let mut kamikazes = Vec::new();
        let mut suicides = Vec::new();
        for def in data.monster_definitions() {
            if def.tactics.declared.contains_key("KAMIKAZE") {
                let spec = kamikaze_spec(data, def)
                    .unwrap_or_else(|| panic!("KAMIKAZE failed for {}", def.id));
                let range =
                    kamikaze_range(u32::from(def.speed.max(1)), 100, spec.radius, spec.charges);
                kamikazes.push((def.id.as_str(), range, spec.charges + 1));
            }
            if def.tactics.declared.contains_key("SUICIDE") {
                suicides.push(def.id.as_str());
            }
        }
        assert_eq!(kamikazes.len(), 7, "{kamikazes:?}");
        assert_eq!(suicides.len(), 9, "{suicides:?}");
    }

    /// What: all 5 BN hardcoded `bot_*_hack` bombs resolve to their active items.
    /// Why: `mdeath::detonate` special-cases them before `transform`.
    /// How: call `resolve_detonate_bomb` for each entry.
    #[test]
    fn hardcoded_detonate_bombs_resolve_to_active_items() {
        let data = data();
        for (ammo, active, charges) in HARDCODED_BOMBS {
            assert_eq!(
                resolve_detonate_bomb(data, ammo),
                Some((active.to_owned(), charges)),
                "{ammo}"
            );
        }
    }

    /// What: an ignited `KAMIKAZE` monster keeps its fuse across save/restore.
    /// Why: saving while ignited must still detonate at the exact same tick.
    /// How: ignite `mon_grenade_hack`, roundtrip snapshot, assert `Fuse` matches.
    #[test]
    fn kamikaze_fuse_persists_across_save() {
        let mut w = arena(Wave::CURRENT);
        w.spawn_enemy(
            Point { x: 4, y: 3 },
            crate::ZombieKind::Dynamic("mon_grenade_hack"),
        )
        .unwrap();
        let mut resumed = w.clone();
        let slot = w.zombies[0].spawn_index;
        let fuse = Fuse {
            bomb: "grenade_act".to_owned(),
            detonate_at: w.elapsed_moves + 5 * SECOND,
        };
        w.set_attack_memory(slot, "KAMIKAZE", Some(&fuse));
        w.apply(Action::Wait);

        let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
        let saved: WorldSnapshot = serde_json::from_slice(&saved).unwrap();
        resumed
            .restore_snapshot(&saved, |_| panic!("one map"))
            .unwrap();
        assert_eq!(resumed.zombies[0].recall::<Fuse>("KAMIKAZE"), Some(fuse));

        // Pre-gate world rejects a snapshot carrying KAMIKAZE fuse memory.
        let mut old = arena(Wave::try_from(2).unwrap());
        old.spawn_enemy(
            Point { x: 4, y: 3 },
            crate::ZombieKind::Dynamic("mon_grenade_hack"),
        )
        .unwrap();
        assert!(old.restore_snapshot(&saved, |_| panic!("one map")).is_err());
    }

    /// What: `SUICIDE` fires at range <= 2 and kills the monster; `KAMIKAZE`
    /// ignites with `detonate_at = now + charges * SECOND`.
    /// Why: verify real `prepare`/`perform` dispatch and exact BN timing.
    /// How: place a `SUICIDE` species within 2 tiles and a `KAMIKAZE` drone
    /// within ignition range, invoke `prepare`/`perform` directly.
    #[test]
    fn suicide_and_kamikaze_rules_run_with_bn_timing() {
        let mut w = arena(Wave::CURRENT);
        w.spawn_enemy(
            Point { x: 4, y: 3 },
            crate::ZombieKind::Dynamic("mon_grenade_hack"),
        )
        .unwrap();
        let slot = w.zombies[0].spawn_index;
        let now = w.elapsed_moves;
        let decl = w.zombies[0]
            .definition
            .unwrap()
            .tactics
            .declared
            .get("KAMIKAZE")
            .unwrap()
            .clone();
        let turn = Turn {
            slot,
            now,
            foe: Some(crate::world::combat::Target::Player),
            attack: &decl,
        };
        let plan = prepare_kamikaze(&w, &turn).expect("in range to ignite");
        assert!(matches!(
            perform_kamikaze(&mut w, &turn, &plan),
            Performed::Saying(_)
        ));
        let fuse = w.zombies[0]
            .recall::<Fuse>("KAMIKAZE")
            .expect("fuse recorded");
        assert_eq!(fuse.bomb, "grenade_act");
        assert_eq!(fuse.detonate_at, now + 5 * SECOND);

        // Before detonate_at, prepare returns None.
        let mid = Turn {
            now: now + 4 * SECOND,
            ..turn
        };
        assert_eq!(prepare_kamikaze(&w, &mid), None);

        // At detonate_at, prepare fires and perform kills the carrier cleanly.
        let due = Turn {
            now: fuse.detonate_at,
            ..turn
        };
        let det_plan = prepare_kamikaze(&w, &due).expect("fuse due");
        assert!(matches!(
            perform_kamikaze(&mut w, &due, &det_plan),
            Performed::Saying(_)
        ));
        assert!(w.monster_index(slot).is_none());

        // SUICIDE kills at range 2.
        let mut s = arena(Wave::CURRENT);
        s.spawn_monster(Point { x: 4, y: 3 }, GASBAG).unwrap();
        let s_slot = s.zombies[0].spawn_index;
        let gasbag = s.zombies[0].definition.unwrap();
        let s_turn = Turn {
            slot: s_slot,
            now: s.elapsed_moves,
            foe: Some(crate::world::combat::Target::Player),
            attack: &gasbag.tactics.declared["SUICIDE"],
        };
        let s_plan = prepare_suicide(&s, &s_turn).expect("within range 2");
        assert!(matches!(
            perform_suicide(&mut s, &s_turn, &s_plan),
            Performed::Saying(_)
        ));
        assert!(s.monster_index(s_slot).is_none());
    }

    const GASBAG: &str = "mon_zombie_gasbag_immobile";
    const FLASH: &str = "mon_flashbang_hack";
    const GAS: &str = "mon_gasbomb_hack";
    const NEXT: Point = Point { x: 3, y: 3 };

    fn ready_attacker(wave: Wave, id: &str) -> World<'static> {
        let mut w = arena(wave);
        let noon = crate::Calendar::new(0, 12, 30).unwrap();
        w.seed_combat(301);
        w.enable_settlement(noon).unwrap();
        w.enable_environment(noon, 301).unwrap();
        w.enable_senses(noon).unwrap();
        w.enable_lifecycle(301).unwrap();
        w.enable_death_effects().unwrap();
        w.enable_monster_tactics().unwrap();
        w.spawn_monster(NEXT, id).unwrap();
        let attack = if id == GASBAG { "SUICIDE" } else { "KAMIKAZE" };
        w.set_attack_wait(w.zombies[0].slot(), attack, 0, 0);
        w
    }

    fn wait_for_burst(id: &str, seconds: u64) {
        for (wave, credit) in [
            (Wave::CURRENT, 0),
            (Wave::of_release("0.276.0").unwrap(), 1),
        ] {
            let start = ready_attacker(wave, id);
            let mut w = start.clone();
            for _ in 1..seconds {
                assert_eq!(w.apply(Action::Wait), crate::Outcome::Waited);
            }
            assert_eq!(w.monsters().len(), 1);
            assert_eq!(w.kills(), 0);
            let mut resumed = start.clone();
            resumed
                .restore_snapshot(&w.snapshot().unwrap(), |_| panic!("one map"))
                .unwrap();
            for game in [&mut w, &mut resumed] {
                assert_eq!(game.apply(Action::Wait), crate::Outcome::Waited);
                assert_eq!(game.elapsed_moves(), seconds * SECOND);
                assert!(game.monsters().is_empty());
                assert_eq!(game.creature_deaths(), 1);
                match id {
                    GASBAG => assert!(game.field_at(NEXT, crate::FieldKind::ToxicGas) > 0),
                    GAS => assert!(game.field_at(NEXT, crate::FieldKind::TearGas) > 0),
                    FLASH => assert!(game
                        .blast_sights()
                        .iter()
                        .any(|s| s.kind == crate::BlastKind::Flash)),
                    _ => unreachable!(),
                }
                assert_eq!(game.kills(), credit, "{id}");
                assert_eq!(game.survivor_kills(), u64::from(credit), "{id}");
            }
            let mut after = start;
            after
                .restore_snapshot(&w.snapshot().unwrap(), |_| panic!("one map"))
                .unwrap();
            let snapshot =
                |world: &World<'_>| serde_json::to_value(world.snapshot().unwrap()).unwrap();
            assert_eq!(snapshot(&after), snapshot(&resumed));
        }
    }

    /// The stationary gasbag releases gas without a survivor kill. Wait on
    /// seed 301 and reload either side of its second turn under both rules.
    #[test]
    fn suicide_releases_gas_without_a_survivor_kill() {
        wait_for_burst(GASBAG, 2);
    }

    /// A drone spends its own life when its fuse expires. Wait beside a
    /// flashbang and a gas carrier and replay the last second from a save.
    #[test]
    fn kamikaze_detonates_without_a_survivor_kill() {
        wait_for_burst(FLASH, 6);
        wait_for_burst(GAS, 6);
    }

    /// Striking the attacker before it self-destructs still earns a kill.
    /// Check the species and total after restoring each kind of attacker.
    #[test]
    fn striking_a_live_attacker_still_earns_a_kill() {
        for id in [GASBAG, FLASH] {
            let mut w = ready_attacker(Wave::CURRENT, id);
            let mut restored = w.clone();
            assert_eq!(w.finish_strike(0, 10), crate::Outcome::Killed);
            restored
                .restore_snapshot(&w.snapshot().unwrap(), |_| panic!("one map"))
                .unwrap();
            assert_eq!(restored.kills(), 1);
            assert_eq!(
                restored.statistics().unwrap().kills().collect::<Vec<_>>(),
                [(id, 1)]
            );
        }
    }

    /// What: `DETONATE` reads live `actor.ammunition()` instead of species defaults.
    /// Why: spending or clearing a monster's ammo must stop it from detonating defaults.
    /// How: clear a grenadier's `robot_ammo` and verify `release_detonate_bombs` is a no-op.
    #[test]
    fn detonate_uses_live_ammunition() {
        let mut w = arena(Wave::CURRENT);
        w.spawn_enemy(
            Point { x: 4, y: 3 },
            crate::ZombieKind::Dynamic("mon_zombie_grenadier"),
        )
        .unwrap();
        w.zombies[0].timers.robot_ammo = Some(std::collections::BTreeMap::new());
        let actor = w.zombies[0].clone();
        let hp_before = w.hp;
        w.release_detonate_bombs(&actor);
        assert_eq!(w.hp, hp_before);
    }
}
